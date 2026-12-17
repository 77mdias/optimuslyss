//! Native agent runtime (M1): one model turn over a [`ModelProvider`], with the
//! deltas coalesced into batches and redacted before they leave (plan §3, req. 8).
//!
//! The runtime knows nothing of the store or the event hub: the core gives it the
//! request, a cancellation token and a sink for the batches, and saves the outcome.

use std::time::{Duration, Instant, SystemTime};

use futures_util::StreamExt;
use oly_domain::TokenUsage;
use oly_domain::events::{StreamDelta, StreamKind};
use oly_providers::{
    FinishReason, ModelProvider, ProviderError, ProviderErrorKind, ProviderEvent, TurnRequest,
    UntrustedDetail,
};
use oly_secrets::Redactor;
use tokio_util::sync::CancellationToken;

/// A batch opens with its first delta and goes out this long after (SRS §12.2: 16–33 ms).
pub const BATCH_WINDOW: Duration = Duration::from_millis(16);
/// A batch past this many bytes goes out before its window ends.
pub const BATCH_MAX_BYTES: usize = 8 * 1024;

/// Deltas ready for the interface, already redacted.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    /// Consecutive deltas of the same kind are merged.
    pub deltas: Vec<StreamDelta>,
    /// When the first delta of the batch arrived (`CoreEvent.at`, delta-to-paint).
    pub first_at: SystemTime,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurnEnd {
    Done,
    /// `task.cancel`: the provider stream was dropped, which closes the HTTP request.
    Cancelled,
    /// The vendor's safety filter stopped the answer (D14).
    ContentBlocked,
    Failed {
        error: ProviderError,
        /// Something had arrived before the error: the partial text stays (`stream_interrupted`).
        after_first_byte: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnOutcome {
    /// Everything that was sent as text deltas, redacted.
    pub text: String,
    pub reasoning: String,
    /// The last usage the provider reported; `None` if it reported none.
    pub usage: Option<TokenUsage>,
    pub end: TurnEnd,
    pub duration: Duration,
}

/// Runs one turn. `emit` gets every batch, in order, the last one before this returns.
pub async fn run_turn(
    provider: &dyn ModelProvider,
    req: TurnRequest,
    cancel: &CancellationToken,
    redactor: &Redactor,
    emit: impl FnMut(Batch),
) -> TurnOutcome {
    run_turn_with_clock(provider, req, cancel, redactor, emit, SystemTime::now).await
}

/// [`run_turn`] with the wall clock injected (tests).
async fn run_turn_with_clock(
    provider: &dyn ModelProvider,
    req: TurnRequest,
    cancel: &CancellationToken,
    redactor: &Redactor,
    mut emit: impl FnMut(Batch),
    clock: impl Fn() -> SystemTime,
) -> TurnOutcome {
    let start = Instant::now();
    let mut stream = provider.stream(req);
    let (mut text_r, mut reasoning_r) = (redactor.stream(), redactor.stream());
    let mut acc = Acc::default();
    let mut usage = None;
    let mut got_any = false;
    let mut arrived = clock();
    let mut in_reasoning = false;
    let end = loop {
        let deadline = acc.deadline;
        let window = async move {
            match deadline {
                Some(d) => tokio::time::sleep_until(d).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break TurnEnd::Cancelled,
            _ = window => acc.flush(&mut emit),
            ev = stream.next() => match ev {
                None => break TurnEnd::Failed {
                    error: ProviderError {
                        kind: ProviderErrorKind::Protocol,
                        status: None,
                        detail: UntrustedDetail::new("stream ended without a finish"),
                        retry_after_ms: None,
                    },
                    after_first_byte: got_any,
                },
                Some(Err(error)) => break TurnEnd::Failed { error, after_first_byte: got_any },
                Some(Ok(ev)) => {
                    got_any = true;
                    arrived = clock();
                    if matches!(ev, ProviderEvent::TextDelta(_) | ProviderEvent::ReasoningDelta(_)) {
                        acc.held_since.get_or_insert(arrived);
                    }
                    match ev {
                        ProviderEvent::TextDelta(t) => {
                            // The answer starts: the whole reasoning goes out now, not at the end.
                            if std::mem::take(&mut in_reasoning) {
                                acc.push(StreamKind::Reasoning, reasoning_r.finish(), arrived, &mut emit);
                                acc.flush(&mut emit);
                            }
                            acc.push(StreamKind::Text, text_r.push(&t), arrived, &mut emit)
                        }
                        ProviderEvent::ReasoningDelta(t) => {
                            in_reasoning = true;
                            acc.push(StreamKind::Reasoning, reasoning_r.push(&t), arrived, &mut emit)
                        }
                        ProviderEvent::Usage(u) => usage = Some(u),
                        ProviderEvent::Finish(FinishReason::ContentFilter) => break TurnEnd::ContentBlocked,
                        ProviderEvent::Finish(_) => break TurnEnd::Done,
                        _ => {}
                    }
                }
            },
        }
    };
    drop(stream);
    acc.push(StreamKind::Text, text_r.finish(), arrived, &mut emit);
    acc.push(
        StreamKind::Reasoning,
        reasoning_r.finish(),
        arrived,
        &mut emit,
    );
    acc.flush(&mut emit);
    TurnOutcome {
        text: acc.text,
        reasoning: acc.reasoning,
        usage,
        end,
        duration: start.elapsed(),
    }
}

#[derive(Default)]
struct Acc {
    text: String,
    reasoning: String,
    batch: Vec<StreamDelta>,
    bytes: usize,
    first_at: Option<SystemTime>,
    /// Arrival of the first delta not yet sent (the redactor may hold it back).
    held_since: Option<SystemTime>,
    deadline: Option<tokio::time::Instant>,
}

impl Acc {
    /// The batch's `at` is the arrival of the first delta held since the last
    /// batch (`held_since`), else `arrived` (`CoreEvent.at`, delta-to-paint).
    fn push(
        &mut self,
        kind: StreamKind,
        text: String,
        arrived: SystemTime,
        emit: &mut impl FnMut(Batch),
    ) {
        if text.is_empty() {
            return;
        }
        if self.first_at.is_none() {
            self.first_at = Some(self.held_since.unwrap_or(arrived));
            self.deadline = Some(tokio::time::Instant::now() + BATCH_WINDOW);
        }
        match kind {
            StreamKind::Reasoning => self.reasoning.push_str(&text),
            _ => self.text.push_str(&text),
        }
        self.bytes += text.len();
        match self.batch.last_mut() {
            Some(last) if last.kind == kind => last.text.push_str(&text),
            _ => self.batch.push(StreamDelta { kind, text }),
        }
        if self.bytes >= BATCH_MAX_BYTES {
            self.flush(emit);
        }
    }

    fn flush(&mut self, emit: &mut impl FnMut(Batch)) {
        self.deadline = None;
        self.bytes = 0;
        if let Some(first_at) = self.first_at.take()
            && !self.batch.is_empty()
        {
            self.held_since = None;
            emit(Batch {
                deltas: std::mem::take(&mut self.batch),
                first_at,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use oly_providers::RemoteModel;
    use oly_secrets::SecretValue;
    use std::sync::Mutex;

    /// Plays `events` (`None` = wait 20 ms), then hangs.
    struct Script(Mutex<Vec<Option<Result<ProviderEvent, ProviderError>>>>);

    impl ModelProvider for Script {
        fn list_models(
            &self,
        ) -> futures_util::future::BoxFuture<'_, Result<Vec<RemoteModel>, ProviderError>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn stream(
            &self,
            _req: TurnRequest,
        ) -> futures_util::stream::BoxStream<'static, Result<ProviderEvent, ProviderError>>
        {
            let events = std::mem::take(&mut *self.0.lock().unwrap());
            stream::iter(events)
                .then(|e| async move {
                    if e.is_none() {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    e
                })
                .filter_map(|e| async move { e })
                .chain(stream::pending())
                .boxed()
        }
    }

    fn text(t: &str) -> Option<Result<ProviderEvent, ProviderError>> {
        Some(Ok(ProviderEvent::TextDelta(t.into())))
    }

    fn req() -> TurnRequest {
        TurnRequest {
            model: "m".into(),
            system: None,
            messages: vec![],
            max_output_tokens: None,
            reasoning: None,
        }
    }

    async fn run(
        events: Vec<Option<Result<ProviderEvent, ProviderError>>>,
        cancel: &CancellationToken,
        redactor: &Redactor,
    ) -> (TurnOutcome, Vec<Batch>) {
        let mut batches = Vec::new();
        let p = Script(Mutex::new(events));
        let out = run_turn(&p, req(), cancel, redactor, |b| batches.push(b)).await;
        (out, batches)
    }

    // The stream redactor holds back the last 127 bytes until more arrives or the
    // turn ends (oly-secrets), so the pieces here are longer than that.
    #[tokio::test(start_paused = true)]
    async fn batches_merge_by_kind_and_close_with_the_window() {
        let (r, a, b, c) = (
            "r".repeat(200),
            "a".repeat(200),
            "b".repeat(200),
            "c".repeat(200),
        );
        let usage = TokenUsage {
            input: 3,
            output: 2,
            ..Default::default()
        };
        let (out, batches) = run(
            vec![
                Some(Ok(ProviderEvent::ReasoningDelta(r.clone()))),
                text(&a),
                text(&b),
                None, // 20 ms: past the 16 ms window
                text(&c),
                Some(Ok(ProviderEvent::Usage(usage))),
                Some(Ok(ProviderEvent::Finish(FinishReason::EndTurn))),
            ],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        assert_eq!(out.end, TurnEnd::Done);
        assert_eq!(out.text, format!("{a}{b}{c}"));
        assert_eq!(out.reasoning, r);
        assert_eq!(out.usage, Some(usage));
        // Reasoning alone (cut when the answer starts), then the window, then the end.
        assert_eq!(batches.len(), 3);
        let kinds = |b: &Batch| b.deltas.iter().map(|d| d.kind).collect::<Vec<_>>();
        assert_eq!(kinds(&batches[0]), [StreamKind::Reasoning]);
        assert_eq!(kinds(&batches[1]), [StreamKind::Text], "a and b merged");
        let sent: String = batches
            .iter()
            .flat_map(|b| b.deltas.iter().filter(|d| d.kind == StreamKind::Text))
            .map(|d| d.text.as_str())
            .collect();
        assert_eq!(sent, out.text, "nothing lost or doubled across batches");
    }

    #[tokio::test(start_paused = true)]
    async fn reasoning_goes_out_whole_when_the_answer_starts() {
        let r = "r".repeat(300);
        let (_, batches) = run(
            vec![
                Some(Ok(ProviderEvent::ReasoningDelta(r.clone()))),
                text(&"a".repeat(300)),
                Some(Ok(ProviderEvent::Finish(FinishReason::EndTurn))),
            ],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        // Without the cut the held-back reasoning tail would only leave with the turn's end.
        assert_eq!(batches[0].deltas.len(), 1);
        assert_eq!(batches[0].deltas[0].kind, StreamKind::Reasoning);
        assert_eq!(batches[0].deltas[0].text, r);
        assert!(
            batches[1..]
                .iter()
                .flat_map(|b| &b.deltas)
                .all(|d| d.kind == StreamKind::Text)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn batch_at_is_the_arrival_of_the_first_held_delta() {
        // 4-byte deltas: the redactor holds them back until 127 bytes pile up.
        let mut events: Vec<_> = (0..64).map(|_| text("abcd")).collect();
        events.push(Some(Ok(ProviderEvent::Finish(FinishReason::EndTurn))));
        let n = std::sync::atomic::AtomicU64::new(0);
        let clock = || {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::time::UNIX_EPOCH + Duration::from_secs(1000 + i)
        };
        let mut batches = Vec::new();
        let p = Script(Mutex::new(events));
        run_turn_with_clock(
            &p,
            req(),
            &CancellationToken::new(),
            &Redactor::new(),
            |b| batches.push(b),
            clock,
        )
        .await;
        // Call 0 is the start; call 1 is the first delta.
        assert_eq!(
            batches[0].first_at,
            std::time::UNIX_EPOCH + Duration::from_secs(1001)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn large_batches_go_out_early() {
        let big = "x".repeat(BATCH_MAX_BYTES + 200);
        let (_, batches) = run(
            vec![
                text(&big),
                text(&"y".repeat(200)),
                Some(Ok(ProviderEvent::Finish(FinishReason::EndTurn))),
            ],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        assert_eq!(batches.len(), 2);
        assert!(batches[0].deltas[0].text.len() >= BATCH_MAX_BYTES);
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_keeps_the_partial_text_and_last_usage() {
        let cancel = CancellationToken::new();
        let usage = TokenUsage {
            input: 10,
            output: 1,
            ..Default::default()
        };
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            c.cancel();
        });
        // The script hangs after its events, like a slow model.
        let (out, batches) = run(
            vec![text("part"), Some(Ok(ProviderEvent::Usage(usage)))],
            &cancel,
            &Redactor::new(),
        )
        .await;
        assert_eq!(out.end, TurnEnd::Cancelled);
        assert_eq!(out.text, "part");
        assert_eq!(out.usage, Some(usage));
        assert_eq!(batches.iter().map(|b| b.deltas.len()).sum::<usize>(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn errors_say_whether_anything_arrived() {
        let err = ProviderError {
            kind: ProviderErrorKind::Network,
            status: None,
            detail: UntrustedDetail::new(""),
            retry_after_ms: None,
        };
        let (out, _) = run(
            vec![Some(Err(err.clone()))],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        assert!(matches!(
            out.end,
            TurnEnd::Failed {
                after_first_byte: false,
                ..
            }
        ));
        let (out, _) = run(
            vec![text("a"), Some(Err(err))],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        assert!(matches!(
            out.end,
            TurnEnd::Failed {
                after_first_byte: true,
                ..
            }
        ));
        assert_eq!(out.text, "a");
        let (out, _) = run(
            vec![Some(Ok(ProviderEvent::Finish(FinishReason::ContentFilter)))],
            &CancellationToken::new(),
            &Redactor::new(),
        )
        .await;
        assert_eq!(out.end, TurnEnd::ContentBlocked);
    }

    #[tokio::test(start_paused = true)]
    async fn a_secret_split_across_deltas_never_leaves() {
        let redactor = Redactor::new();
        let secret = "sk-canary-0123456789abcdef";
        redactor.add(&SecretValue::new(secret.into())).unwrap();
        let (out, batches) = run(
            vec![
                text("key: sk-canary-01"),
                None,
                text("23456789abcdef done"),
                Some(Ok(ProviderEvent::Finish(FinishReason::EndTurn))),
            ],
            &CancellationToken::new(),
            &redactor,
        )
        .await;
        let sent: String = batches
            .iter()
            .flat_map(|b| b.deltas.iter().map(|d| d.text.as_str()))
            .collect();
        assert_eq!(sent, out.text);
        assert!(!sent.contains("canary") && sent.contains("done"), "{sent}");
    }
}
