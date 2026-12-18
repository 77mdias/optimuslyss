//! Per-server log ring (plan §6.4): at most 1,000 lines and 256 KiB, each line
//! at most 1 KiB and redacted before it enters. Lives in the core's memory only.

use std::collections::VecDeque;

use oly_domain::events::McpLogLine;
use tokio::io::{AsyncRead, AsyncReadExt};

pub const RING_LINES: usize = 1000;
pub const RING_BYTES: usize = 256 * 1024;
pub const LINE_MAX: usize = 1024;

#[derive(Default)]
pub(crate) struct Ring {
    lines: VecDeque<McpLogLine>,
    bytes: usize,
    next_seq: u32,
}

impl Ring {
    /// Appends a line (already redacted and cut) and returns it with its `seq`.
    pub fn push(
        &mut self,
        stream: &str,
        agent_id: Option<&str>,
        at: String,
        text: String,
    ) -> McpLogLine {
        let line = McpLogLine {
            seq: self.next_seq,
            at,
            stream: stream.to_owned(),
            agent_id: agent_id.map(str::to_owned),
            text,
        };
        self.next_seq = self.next_seq.wrapping_add(1);
        self.bytes += line.text.len();
        self.lines.push_back(line.clone());
        while self.lines.len() > RING_LINES || self.bytes > RING_BYTES {
            match self.lines.pop_front() {
                Some(old) => self.bytes -= old.text.len(),
                None => break,
            }
        }
        line
    }

    /// Up to `limit` lines older than `before_seq` (all when `None`), oldest
    /// first, and whether older ones remain.
    pub fn page(&self, before_seq: Option<u32>, limit: u32) -> (Vec<McpLogLine>, bool) {
        let older: Vec<&McpLogLine> = self
            .lines
            .iter()
            .filter(|l| before_seq.is_none_or(|b| l.seq < b))
            .collect();
        let take = (limit as usize).min(older.len());
        let start = older.len() - take;
        (
            older[start..].iter().map(|l| (*l).clone()).collect(),
            start > 0,
        )
    }
}

/// Cuts `text` to [`LINE_MAX`] bytes on a char boundary.
pub(crate) fn cut_line(mut text: String) -> String {
    if text.len() > LINE_MAX {
        let mut end = LINE_MAX;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

/// Splits a stream into lines without ever holding more than [`LINE_MAX`]
/// bytes of one line: the rest of a long line is read and dropped (A-17: a
/// server writing 100 MiB without a newline costs no memory).
pub(crate) struct Lines<R> {
    inner: R,
    current: Vec<u8>,
    /// The current line passed `LINE_MAX`; drop bytes until its newline.
    overflow: bool,
    ready: VecDeque<String>,
    done: bool,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            current: Vec::new(),
            overflow: false,
            ready: VecDeque::new(),
            done: false,
        }
    }

    /// The next line; `None` at the end of the stream (or on a read error).
    pub async fn next(&mut self) -> Option<String> {
        let mut buf = [0u8; 8192];
        loop {
            if let Some(line) = self.ready.pop_front() {
                return Some(line);
            }
            if self.done {
                return None;
            }
            let n = self.inner.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                self.done = true;
                if !self.current.is_empty() || self.overflow {
                    self.flush();
                }
                continue;
            }
            for &b in &buf[..n] {
                if b == b'\n' {
                    self.flush();
                } else if self.current.len() < LINE_MAX {
                    self.current.push(b);
                } else {
                    self.overflow = true;
                }
            }
        }
    }

    fn flush(&mut self) {
        let mut text = String::from_utf8_lossy(&self.current)
            .trim_end_matches('\r')
            .to_owned();
        if self.overflow {
            text.push('…');
        }
        self.ready.push_back(text);
        self.current.clear();
        self.overflow = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_the_newest_lines_within_both_caps() {
        let mut ring = Ring::default();
        for i in 0..1500 {
            ring.push("stderr", None, String::new(), format!("{i}"));
        }
        let (page, more) = ring.page(None, 5000);
        assert_eq!(page.len(), RING_LINES);
        assert_eq!(page.first().map(|l| l.seq), Some(500));
        assert!(!more);

        let mut ring = Ring::default();
        for _ in 0..400 {
            ring.push("stderr", None, String::new(), "x".repeat(LINE_MAX));
        }
        assert_eq!(ring.page(None, 5000).0.len(), RING_BYTES / LINE_MAX);
    }

    #[test]
    fn pages_go_backwards_from_before_seq() {
        let mut ring = Ring::default();
        for i in 0..10 {
            ring.push("app", Some("a"), String::new(), format!("{i}"));
        }
        let (page, more) = ring.page(None, 3);
        assert_eq!(page.iter().map(|l| l.seq).collect::<Vec<_>>(), [7, 8, 9]);
        assert!(more);
        let (page, more) = ring.page(Some(2), 3);
        assert_eq!(page.iter().map(|l| l.seq).collect::<Vec<_>>(), [0, 1]);
        assert!(!more);
    }

    #[tokio::test]
    async fn a_line_without_newline_never_grows_past_the_cap() {
        let mut data = vec![b'a'; 3 * 1024 * 1024];
        data.extend_from_slice(b"\nshort\r\nlast");
        let mut lines = Lines::new(&data[..]);
        let first = lines.next().await.unwrap_or_default();
        assert_eq!(first.len(), LINE_MAX + '…'.len_utf8());
        assert_eq!(lines.next().await.as_deref(), Some("short"));
        assert_eq!(lines.next().await.as_deref(), Some("last"));
        assert_eq!(lines.next().await, None);
    }
}
