//! 流式输出中的 `<think>` / `<thinking>` / `<thought>` 标签剥离器

#[derive(Debug, Default)]
/// 流式思考标签状态机过滤器：
/// 隔离跨任意 SSE 分片拆分的推理标签，确保原始标签与思考内容绝不泄露到用户可见正文。
pub(super) struct StreamingThinkFilter {
    in_think: bool,
    pending: String,
}

impl StreamingThinkFilter {
    const OPEN_TAGS: [&'static str; 3] = ["<think>", "<thinking>", "<thought>"];
    const CLOSE_TAGS: [&'static str; 3] = ["</think>", "</thinking>", "</thought>"];

    fn find_ascii_tag_ci(haystack: &str, tag: &str) -> Option<usize> {
        let h = haystack.as_bytes();
        let t = tag.as_bytes();
        if t.len() > h.len() {
            return None;
        }
        (0..=h.len() - t.len()).find(|&i| h[i..i + t.len()].eq_ignore_ascii_case(t))
    }

    fn partial_tag_prefix_len(haystack: &str, tag: &str) -> usize {
        let h = haystack.as_bytes();
        let t = tag.as_bytes();
        let max_len = h.len().min(t.len().saturating_sub(1));
        for len in (1..=max_len).rev() {
            if h[h.len() - len..].eq_ignore_ascii_case(&t[..len]) {
                return len;
            }
        }
        0
    }

    pub(super) fn push(&mut self, input: &str) -> (String, String) {
        self.pending.push_str(input);
        let mut visible = String::new();
        let mut thinking = String::new();
        loop {
            let tags = if self.in_think {
                Self::CLOSE_TAGS
            } else {
                Self::OPEN_TAGS
            };
            let found = tags
                .iter()
                .filter_map(|tag| {
                    Self::find_ascii_tag_ci(&self.pending, tag).map(|pos| (pos, tag.len()))
                })
                .min();
            if let Some((pos, tag_len)) = found {
                if pos > 0 {
                    if self.in_think {
                        thinking.push_str(&self.pending[..pos]);
                    } else {
                        visible.push_str(&self.pending[..pos]);
                    }
                }
                self.pending.drain(..pos + tag_len);
                self.in_think = !self.in_think;
                continue;
            }
            let keep = tags
                .iter()
                .map(|tag| Self::partial_tag_prefix_len(&self.pending, tag))
                .max()
                .unwrap_or(0);
            let emit_end = self.pending.len() - keep;
            if emit_end > 0 {
                if self.in_think {
                    thinking.push_str(&self.pending[..emit_end]);
                } else {
                    visible.push_str(&self.pending[..emit_end]);
                }
                self.pending.drain(..emit_end);
            }
            break;
        }
        (visible, thinking)
    }

    pub(super) fn finish(&mut self) -> (String, String) {
        let rest = std::mem::take(&mut self.pending);
        if rest.is_empty() {
            return (String::new(), String::new());
        }
        if self.in_think {
            (String::new(), rest)
        } else {
            (rest, String::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_all_reasoning_tags_across_chunks() {
        for tag in ["think", "thinking", "thought"] {
            let mut filter = StreamingThinkFilter::default();
            let text = format!("甲<{tag}>推演</{tag}>乙");
            let (mut visible, mut thinking) = (String::new(), String::new());
            for ch in text.chars() {
                let (v, t) = filter.push(&ch.to_string());
                visible.push_str(&v);
                thinking.push_str(&t);
            }
            visible.push_str(&filter.finish().0);
            assert_eq!((visible.as_str(), thinking.as_str()), ("甲乙", "推演"), "{tag}");
        }
    }
}
