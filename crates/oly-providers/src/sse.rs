//! Minimal Server-Sent Events parser with a size cap per line and per event (S-14).

pub(crate) const MAX_EVENT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SseEvent {
    /// `event:` field; empty when absent.
    pub event: String,
    pub data: String,
}

#[derive(Default)]
pub(crate) struct SseParser {
    buf: Vec<u8>,
    /// Bytes of `buf` already searched for a newline.
    scanned: usize,
    current: SseEvent,
    has_data: bool,
}

impl SseParser {
    /// Feeds bytes; complete events land in `out`. `Err` when a line or event
    /// passes [`MAX_EVENT_BYTES`] or is not UTF-8.
    pub(crate) fn push(
        &mut self,
        chunk: &[u8],
        out: &mut Vec<SseEvent>,
    ) -> Result<(), &'static str> {
        self.buf.extend_from_slice(chunk);
        let mut start = 0;
        let mut from = self.scanned;
        while let Some(nl) = self.buf[from..].iter().position(|&b| b == b'\n') {
            let end = from + nl;
            let line = self.buf[start..end]
                .strip_suffix(b"\r")
                .unwrap_or(&self.buf[start..end]);
            let line = std::str::from_utf8(line)
                .map_err(|_| "SSE line is not UTF-8")?
                .to_owned();
            start = end + 1;
            from = start;
            self.line(&line, out)?;
        }
        self.buf.drain(..start);
        self.scanned = self.buf.len();
        if self.buf.len() > MAX_EVENT_BYTES {
            return Err("SSE line too long");
        }
        Ok(())
    }

    /// End of body: an event without its closing blank line is dropped (SSE spec),
    /// so a cut connection never yields half an event.
    pub(crate) fn finish(&mut self) {
        self.buf.clear();
        self.scanned = 0;
        self.current = SseEvent::default();
        self.has_data = false;
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) -> Result<(), &'static str> {
        if line.is_empty() {
            if self.has_data {
                out.push(std::mem::take(&mut self.current));
            }
            self.current = SseEvent::default();
            self.has_data = false;
            return Ok(());
        }
        if line.starts_with(':') {
            return Ok(()); // comment / keep-alive (OpenRouter `: OPENROUTER PROCESSING`)
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.current.event = value.to_owned(),
            "data" => {
                if self.has_data {
                    self.current.data.push('\n');
                }
                self.current.data.push_str(value);
                self.has_data = true;
                if self.current.data.len() > MAX_EVENT_BYTES {
                    return Err("SSE event too large");
                }
            }
            _ => {} // id, retry: unused
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(chunks: &[&[u8]]) -> Vec<SseEvent> {
        let mut p = SseParser::default();
        let mut out = Vec::new();
        for c in chunks {
            p.push(c, &mut out).unwrap();
        }
        p.finish();
        out
    }

    #[test]
    fn events_split_across_chunks_crlf_comments_and_tail() {
        let out = parse(&[
            b"event: ping\r\ndata: {}\r\n\r\n: keep-alive\n\nevent: message_delta\nda",
            b"ta: {\"a\":\n",
            b"data: 1}\n\ndata: [DONE]\n\ndata: {\"cut",
        ]);
        assert_eq!(
            out,
            vec![
                SseEvent {
                    event: "ping".into(),
                    data: "{}".into()
                },
                SseEvent {
                    event: "message_delta".into(),
                    data: "{\"a\":\n1}".into()
                },
                SseEvent {
                    event: String::new(),
                    data: "[DONE]".into()
                },
            ]
        );
    }

    #[test]
    fn utf8_split_inside_a_chunk_boundary() {
        let s = "data: olá\n\n".as_bytes();
        // Byte 9 is inside the two bytes of `á`: decoding per chunk would fail here.
        let out = parse(&[&s[..9], &s[9..]]);
        assert_eq!(out[0].data, "olá");
    }

    #[test]
    fn oversized_line_is_refused() {
        let mut p = SseParser::default();
        let big = vec![b'a'; MAX_EVENT_BYTES + 1];
        assert!(p.push(&big, &mut Vec::new()).is_err());
    }
}
