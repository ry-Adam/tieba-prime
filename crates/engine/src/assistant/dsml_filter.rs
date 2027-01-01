//! DeepSeek DSML / XML 工具调用泄漏拦截、流式抑制与安全恢复器
//!
//! 部分 DeepSeek / 兼容代理在推理或工具名轻微偏差时，会把内部工具调用标签
//! （如 `<[DSML] calls>...`、`<｜DSML｜function_calls>...`、`<tool_call>...`）
//! 直接泄漏到普通文本 `content` 中。本模块提供：
//! 1. `StreamingToolMarkupFilter`：流式阶段抑制疑似工具标签块，防止原始标签闪屏；
//! 2. `extract_and_strip_leaked_tool_markup`：从单轮完整文本中剥离全部泄漏标签，
//!    并在原工具调用列表为空时，将合法且已启用的工具调用恢复为标准 `LlmToolCall`。

use serde_json::{Map, Value};

use crate::llm::{LlmToolCall, LlmToolDef};

const OPEN_MARKERS: &[&str] = &[
    "<[DSML] calls>",
    "<[DSML] function_calls>",
    "<[DSML] invoke",
    "<｜DSML｜function_calls>",
    "<｜DSML｜calls>",
    "<｜DSML｜invoke",
    "<|DSML|function_calls>",
    "<|DSML|calls>",
    "<|DSML|invoke",
    "<function_calls>",
    "<tool_call>",
];

const CLOSE_MARKERS: &[&str] = &[
    "</[DSML] calls>",
    "</[DSML] function_calls>",
    "</｜DSML｜function_calls>",
    "</｜DSML｜calls>",
    "</|DSML|function_calls>",
    "</|DSML|calls>",
    "</function_calls>",
    "</tool_call>",
];

const MAX_PREFIX_LEN: usize = 32;

/// 流式阶段的工具标签过滤器：把进入可见流之前的 DSML / `<tool_call>` 块吞掉，
/// 正常正文零延迟透传；遇到 `<` 且可能匹配标记前缀时短暂缓冲最多 32 字节。
#[derive(Debug, Default)]
pub(super) struct StreamingToolMarkupFilter {
    pending: String,
    in_block: bool,
    block_buf: String,
}

impl StreamingToolMarkupFilter {
    pub(super) fn push(&mut self, delta: &str) -> String {
        if delta.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        if self.in_block {
            self.block_buf.push_str(delta);
            self.drain_block(&mut out);
            return out;
        }
        self.pending.push_str(delta);
        self.drain_normal(&mut out);
        out
    }

    pub(super) fn finish(&mut self) -> String {
        if self.in_block {
            self.block_buf.clear();
            self.in_block = false;
            return String::new();
        }
        let rem = std::mem::take(&mut self.pending);
        if looks_like_markup_start(&rem) {
            String::new()
        } else {
            rem
        }
    }

    fn drain_normal(&mut self, out: &mut String) {
        if let Some(pos) = find_first_open_marker(&self.pending) {
            out.push_str(&self.pending[..pos]);
            let rest = self.pending[pos..].to_string();
            self.pending.clear();
            self.in_block = true;
            self.block_buf.push_str(&rest);
            self.drain_block(out);
            return;
        }
        if let Some(lt) = self.pending.rfind('<') {
            let tail = &self.pending[lt..];
            if tail.len() < MAX_PREFIX_LEN && is_possible_open_prefix(tail) {
                out.push_str(&self.pending[..lt]);
                self.pending = tail.to_string();
                return;
            }
        }
        out.push_str(&self.pending);
        self.pending.clear();
    }

    fn drain_block(&mut self, out: &mut String) {
        if let Some((end_pos, close_len)) = find_first_close_marker(&self.block_buf) {
            let after = self.block_buf[end_pos + close_len..].to_string();
            self.block_buf.clear();
            self.in_block = false;
            if !after.is_empty() {
                self.pending.push_str(&after);
                self.drain_normal(out);
            }
        }
    }
}

fn find_first_open_marker(s: &str) -> Option<usize> {
    OPEN_MARKERS.iter().filter_map(|m| s.find(m)).min()
}

fn find_first_close_marker(s: &str) -> Option<(usize, usize)> {
    CLOSE_MARKERS
        .iter()
        .filter_map(|m| s.find(m).map(|pos| (pos, m.len())))
        .min_by_key(|(pos, _)| *pos)
}

fn is_possible_open_prefix(tail: &str) -> bool {
    OPEN_MARKERS.iter().any(|m| m.starts_with(tail))
}

fn looks_like_markup_start(s: &str) -> bool {
    let t = s.trim_start();
    OPEN_MARKERS.iter().any(|m| t.starts_with(m))
        || t.starts_with("<[DSML]")
        || t.starts_with("<｜DSML｜")
        || t.starts_with("<|DSML|")
}

#[derive(Debug, Default)]
pub(super) struct LeakedToolParseResult {
    pub cleaned_text: String,
    pub recovered_calls: Vec<LlmToolCall>,
    pub had_leaked_markup: bool,
}

/// 从完整回复文本中剥离所有 DSML / `<function_calls>` / `<tool_call>` 泄漏块，
/// 并尝试把其中指向已启用工具的调用解析为标准 `LlmToolCall`。
pub(super) fn extract_and_strip_leaked_tool_markup(
    content: &str,
    allowed_tools: &[LlmToolDef],
) -> LeakedToolParseResult {
    if !content.contains("DSML")
        && !content.contains("<function_calls>")
        && !content.contains("<tool_call>")
    {
        return LeakedToolParseResult {
            cleaned_text: content.to_string(),
            recovered_calls: Vec::new(),
            had_leaked_markup: false,
        };
    }

    let mut cleaned = String::with_capacity(content.len());
    let mut recovered = Vec::new();
    let mut had_leaked = false;
    let mut cursor = 0usize;
    let mut call_seq = 0usize;

    while cursor < content.len() {
        let slice = &content[cursor..];
        let Some(rel_start) = find_first_open_marker(slice) else {
            cleaned.push_str(slice);
            break;
        };
        had_leaked = true;
        cleaned.push_str(&slice[..rel_start]);
        let block_start = cursor + rel_start;
        let block_slice = &content[block_start..];
        let (block_body, next_cursor) =
            if let Some((rel_end, close_len)) = find_first_close_marker(block_slice) {
                (
                    &block_slice[..rel_end + close_len],
                    block_start + rel_end + close_len,
                )
            } else {
                // 未闭合的尾部 DSML/tool_call 块直接整体截断，避免半截标签泄漏
                (block_slice, content.len())
            };

        for parsed in parse_calls_in_block(block_body, allowed_tools, &mut call_seq) {
            recovered.push(parsed);
        }
        cursor = next_cursor;
    }

    LeakedToolParseResult {
        cleaned_text: cleaned.trim().to_string(),
        recovered_calls: recovered,
        had_leaked_markup: had_leaked,
    }
}

fn parse_calls_in_block(
    block: &str,
    allowed_tools: &[LlmToolDef],
    call_seq: &mut usize,
) -> Vec<LlmToolCall> {
    let mut out = Vec::new();

    // 1. JSON `<tool_call>{...}</tool_call>`
    if block.starts_with("<tool_call>") {
        let inner = block
            .trim_start_matches("<tool_call>")
            .trim_end_matches("</tool_call>")
            .trim();
        if let Ok(v) = serde_json::from_str::<Value>(inner)
            && let Some(raw_name) = v.get("name").and_then(Value::as_str)
            && let Some(canonical) = resolve_allowed_tool_name(raw_name, allowed_tools)
        {
            let args = v
                .get("arguments")
                .or_else(|| v.get("parameters"))
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            let args = match args {
                Value::String(s) => serde_json::from_str::<Value>(&s)
                    .unwrap_or_else(|_| Value::Object(Map::new())),
                other => other,
            };
            *call_seq += 1;
            out.push(LlmToolCall {
                id: format!("recovered_dsml_{}", *call_seq),
                name: canonical,
                arguments: args,
            });
        }
        return out;
    }

    // 2. DSML / XML `<[DSML] invoke name="..."> ... <... parameter name="...">val</... parameter> ... </... invoke>`
    let invoke_markers = ["<[DSML] invoke", "<｜DSML｜invoke", "<|DSML|invoke", "<invoke"];
    let invoke_end_markers = [
        "</[DSML] invoke>",
        "</｜DSML｜invoke>",
        "</|DSML|invoke>",
        "</invoke>",
    ];

    let mut pos = 0usize;
    while pos < block.len() {
        let sub = &block[pos..];
        let Some((rel_open, _)) = invoke_markers
            .iter()
            .filter_map(|m| sub.find(m).map(|i| (i, m.len())))
            .min_by_key(|(i, _)| *i)
        else {
            break;
        };
        let open_start = pos + rel_open;
        let Some(tag_end_rel) = block[open_start..].find('>') else {
            break;
        };
        let header = &block[open_start..open_start + tag_end_rel];
        let body_start = open_start + tag_end_rel + 1;
        let (body, after_invoke) = if let Some((rel_close, clen)) = invoke_end_markers
            .iter()
            .filter_map(|m| block[body_start..].find(m).map(|i| (i, m.len())))
            .min_by_key(|(i, _)| *i)
        {
            (&block[body_start..body_start + rel_close], body_start + rel_close + clen)
        } else {
            (&block[body_start..], block.len())
        };

        if let Some(raw_name) = extract_attr(header, "name")
            && let Some(canonical) = resolve_allowed_tool_name(&raw_name, allowed_tools)
        {
            let args = parse_dsml_parameters(body);
            *call_seq += 1;
            out.push(LlmToolCall {
                id: format!("recovered_dsml_{}", *call_seq),
                name: canonical,
                arguments: Value::Object(args),
            });
        }
        pos = after_invoke;
    }

    out
}

fn parse_dsml_parameters(body: &str) -> Map<String, Value> {
    let mut map = Map::new();
    let param_opens = [
        "<[DSML] parameter",
        "<｜DSML｜parameter",
        "<|DSML|parameter",
        "<parameter",
    ];
    let param_closes = [
        "</[DSML] parameter>",
        "</｜DSML｜parameter>",
        "</|DSML|parameter>",
        "</parameter>",
    ];

    let mut pos = 0usize;
    while pos < body.len() {
        let sub = &body[pos..];
        let Some((rel_open, _)) = param_opens
            .iter()
            .filter_map(|m| sub.find(m).map(|i| (i, m.len())))
            .min_by_key(|(i, _)| *i)
        else {
            break;
        };
        let open_start = pos + rel_open;
        let Some(tag_end_rel) = body[open_start..].find('>') else {
            break;
        };
        let header = &body[open_start..open_start + tag_end_rel];
        let val_start = open_start + tag_end_rel + 1;
        let Some((rel_close, clen)) = param_closes
            .iter()
            .filter_map(|m| body[val_start..].find(m).map(|i| (i, m.len())))
            .min_by_key(|(i, _)| *i)
        else {
            break;
        };
        let raw_val = body[val_start..val_start + rel_close].trim();
        let force_string = extract_attr(header, "string")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        if let Some(name) = extract_attr(header, "name") {
            let value = if force_string {
                Value::String(raw_val.to_string())
            } else {
                serde_json::from_str::<Value>(raw_val)
                    .unwrap_or_else(|_| Value::String(raw_val.to_string()))
            };
            map.insert(name, value);
        }
        pos = val_start + rel_close + clen;
    }
    map
}

fn extract_attr(tag_header: &str, attr_name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{attr_name}={quote}");
        if let Some(idx) = tag_header.find(&needle) {
            let start = idx + needle.len();
            if let Some(end_rel) = tag_header[start..].find(quote) {
                return Some(tag_header[start..start + end_rel].trim().to_string());
            }
        }
    }
    None
}

fn resolve_allowed_tool_name(raw_name: &str, allowed_tools: &[LlmToolDef]) -> Option<String> {
    let trimmed = raw_name.trim();
    if allowed_tools.iter().any(|t| t.name == trimmed) {
        return Some(trimmed.to_string());
    }
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "search_web" | "websearch" | "google_search" | "bing_search" | "internet_search"
        | "online_search" => "web_search",
        "read_web_page" | "fetch_url" | "browse_url" | "get_web_page" | "open_url" => {
            "fetch_web_page"
        }
        _ => return None,
    };
    if allowed_tools.iter().any(|t| t.name == normalized) {
        Some(normalized.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::tool_catalog;

    fn all_tool_defs() -> Vec<LlmToolDef> {
        tool_catalog()
            .into_iter()
            .map(|t| LlmToolDef {
                name: t.name.to_string(),
                description: t.description.to_string(),
                parameters: t.parameters,
            })
            .collect()
    }

    #[test]
    fn recovers_deepseek_dsml_search_web_alias_when_web_search_enabled() {
        let raw = r#"<[DSML] calls>
<[DSML] invoke name="search_web">
<[DSML] parameter name="query" string="true">小王避难所吧 百度贴吧</[DSML] parameter>
</[DSML] invoke>
</[DSML] calls>"#;
        let allowed = all_tool_defs();
        let parsed = extract_and_strip_leaked_tool_markup(raw, &allowed);
        assert!(parsed.had_leaked_markup);
        assert!(parsed.cleaned_text.is_empty());
        assert_eq!(parsed.recovered_calls.len(), 1);
        assert_eq!(parsed.recovered_calls[0].name, "web_search");
        assert_eq!(
            parsed.recovered_calls[0].arguments["query"],
            "小王避难所吧 百度贴吧"
        );
    }

    #[test]
    fn strips_dsml_without_recovering_when_tool_disabled() {
        let raw = r#"<[DSML] calls>
<[DSML] invoke name="search_web">
<[DSML] parameter name="query" string="true">小王避难所吧</[DSML] parameter>
</[DSML] invoke>
</[DSML] calls>"#;
        let allowed: Vec<LlmToolDef> = all_tool_defs()
            .into_iter()
            .filter(|t| t.name != "web_search")
            .collect();
        let parsed = extract_and_strip_leaked_tool_markup(raw, &allowed);
        assert!(parsed.had_leaked_markup);
        assert!(parsed.cleaned_text.is_empty());
        assert!(parsed.recovered_calls.is_empty());
    }

    #[test]
    fn streaming_filter_suppresses_dsml_and_passes_normal_text() {
        let mut f = StreamingToolMarkupFilter::default();
        let mut visible = String::new();
        for chunk in [
            "我先查一下。",
            "<[DS",
            "ML] calls>\n<[DSML] invoke name=\"search_web\">",
            "</[DSML] calls>",
            "查好了。",
        ] {
            visible.push_str(&f.push(chunk));
        }
        visible.push_str(&f.finish());
        assert_eq!(visible, "我先查一下。查好了。");
    }

    #[test]
    fn handles_fullwidth_dsml_and_tool_call_json() {
        let allowed = all_tool_defs();
        let fw = r#"<｜DSML｜function_calls><｜DSML｜invoke name="web_search"><｜DSML｜parameter name="query" string="true">炉石传说</｜DSML｜parameter><｜DSML｜parameter name="limit" string="false">3</｜DSML｜parameter></｜DSML｜invoke></｜DSML｜function_calls>"#;
        let p = extract_and_strip_leaked_tool_markup(fw, &allowed);
        assert!(p.had_leaked_markup);
        assert_eq!(p.recovered_calls.len(), 1);
        assert_eq!(p.recovered_calls[0].name, "web_search");
        assert_eq!(p.recovered_calls[0].arguments["limit"], 3);

        let tc = r#"<tool_call>{"name":"web_search","arguments":{"query":"测试"}}</tool_call>"#;
        let p2 = extract_and_strip_leaked_tool_markup(tc, &allowed);
        assert_eq!(p2.recovered_calls.len(), 1);
        assert_eq!(p2.recovered_calls[0].arguments["query"], "测试");
    }
}
