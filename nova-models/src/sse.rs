//! Minimal Server-Sent Events decoder shared by the cloud providers.
//!
//! Bytes are buffered until a complete line arrives, so a multi-byte UTF-8
//! character split across network chunks is never corrupted (line breaks are
//! ASCII and cannot occur inside a multi-byte sequence).

/// One dispatched SSE event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` field, if the server sent one.
    pub event: Option<String>,
    /// All `data:` lines of the event joined with `\n`.
    pub data: String,
}

#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed raw bytes and return every event completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buffer.extend_from_slice(bytes);
        let mut events = Vec::new();
        while let Some(pos) = self.buffer.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=pos).collect();
            line.pop(); // '\n'
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if let Some(event) = self.process_line(&line) {
                events.push(event);
            }
        }
        events
    }

    /// Flush a trailing event when the stream ends without a blank line.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if !self.buffer.is_empty() {
            let rest = std::mem::take(&mut self.buffer);
            let line = String::from_utf8_lossy(&rest)
                .trim_end_matches('\r')
                .to_string();
            if let Some(event) = self.process_line(&line) {
                return Some(event);
            }
        }
        self.dispatch()
    }

    fn process_line(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            return self.dispatch();
        }
        if line.starts_with(':') {
            return None; // comment / keep-alive
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            _ => {} // id, retry, unknown fields are not needed
        }
        None
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let event = self.event.take();
        if self.data.is_empty() {
            return None;
        }
        let data = std::mem::take(&mut self.data).join("\n");
        Some(SseEvent { event, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(events: &[SseEvent]) -> Vec<&str> {
        events.iter().map(|e| e.data.as_str()).collect()
    }

    #[test]
    fn decodes_events_with_names_comments_and_crlf() {
        let mut d = SseDecoder::new();
        let events = d.push(
            b": keep-alive\r\nevent: message_start\r\ndata: {\"a\":1}\r\n\r\ndata: [DONE]\n\n",
        );
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event.as_deref(), Some("message_start"));
        assert_eq!(events[0].data, "{\"a\":1}");
        assert_eq!(events[1].event, None);
        assert_eq!(events[1].data, "[DONE]");
    }

    #[test]
    fn events_split_across_chunks_and_inside_utf8_are_intact() {
        let full = "data: {\"t\":\"héllo 👋\"}\n\n".as_bytes();
        let mut d = SseDecoder::new();
        let mut events = Vec::new();
        // Split byte-by-byte, which cuts through the multi-byte characters.
        for b in full {
            events.extend(d.push(std::slice::from_ref(b)));
        }
        assert_eq!(data(&events), vec!["{\"t\":\"héllo 👋\"}"]);
    }

    #[test]
    fn multiple_data_lines_are_joined_and_empty_events_skipped() {
        let mut d = SseDecoder::new();
        let events = d.push(b"event: ping\n\ndata: a\ndata: b\n\n");
        assert_eq!(data(&events), vec!["a\nb"]);
        assert_eq!(
            events[0].event, None,
            "event name must reset after dispatch"
        );
    }

    #[test]
    fn finish_flushes_an_unterminated_event() {
        let mut d = SseDecoder::new();
        assert!(d.push(b"data: tail").is_empty());
        assert_eq!(d.finish().map(|e| e.data), Some("tail".to_string()));
        assert_eq!(d.finish(), None);
    }
}
