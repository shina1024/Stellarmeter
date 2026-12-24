#[cfg(test)]
mod json_tests;
use crate::ini::Options;
use crate::pattern::Pattern;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    io::Read,
    sync::{Arc, LazyLock},
    time::Duration,
};
use url::Url;

const LIMIT: u64 = 4 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = "Rainmeter WebParser plugin";
static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into()
});

#[derive(Clone)]
pub struct Request {
    url: Url,
    pattern: Option<Pattern>,
    pub json: bool,
    user_agent: String,
    headers: Vec<(String, String)>,
}

pub enum Response {
    Captures(Vec<String>),
    Json(serde_json::Value),
    ParseError(anyhow::Error),
}

impl Request {
    pub fn fetch(&self) -> Result<Response> {
        let text = match self.url.scheme() {
            "file" => {
                ensure!(
                    self.url.host_str().is_none_or(|host| host == "localhost"),
                    "file URL must refer to a local path"
                );
                let path = self
                    .url
                    .to_file_path()
                    .map_err(|_| anyhow::anyhow!("invalid file URL"))?;
                let mut text = String::new();
                File::open(path)?
                    .take(LIMIT + 1)
                    .read_to_string(&mut text)?;
                ensure!(text.len() as u64 <= LIMIT, "file too large");
                text
            }
            "http" | "https" => {
                let mut request = CLIENT
                    .get(self.url.as_str())
                    .header("User-Agent", self.user_agent.as_str());
                for (name, value) in &self.headers {
                    request = request.header(name.as_str(), value.as_str());
                }
                request
                    .call()?
                    .body_mut()
                    .with_config()
                    .limit(LIMIT)
                    .read_to_string()?
            }
            _ => bail!("unsupported URL scheme"),
        };
        Ok(self.parse(&text).unwrap_or_else(Response::ParseError))
    }

    fn parse(&self, text: &str) -> Result<Response> {
        if self.json {
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            Ok(Response::Json(serde_json::from_str(text)?))
        } else {
            Ok(Response::Captures(captures(self.pattern.as_ref(), text)?))
        }
    }
}

fn captures(pattern: Option<&Pattern>, input: &str) -> Result<Vec<String>> {
    let Some(pattern) = pattern else {
        return Ok(vec![input.to_string()]);
    };
    let mut output = Vec::new();
    pattern.for_matches(input, |_, groups| {
        let mut bytes = 0;
        for index in 0..groups.len().min(100) {
            let text = groups.get(index)?.unwrap_or_default();
            bytes += text.len();
            ensure!(bytes <= LIMIT as usize * 3, "captured text too large");
            output.push(text.to_owned());
        }
        Ok(false)
    })?;
    ensure!(!output.is_empty(), "RegExp did not match");
    Ok(output)
}

enum Input {
    Parent {
        name: String,
        pattern: Option<Pattern>,
    },
    Fetch(Arc<Request>),
}

pub struct Web {
    input: Input,
    pointer: Option<String>,
    index: usize,
    second: usize,
    decode_references: u8,
    decode_code_points: bool,
    pub value: String,
    error: String,
    remaining: u32,
    interval: u32,
    ready: bool,
}

impl Web {
    pub fn parse(opts: &Options) -> Result<Self> {
        let source = opts.get("url").context("WebParser requires URL")?;
        let pattern = opts
            .get("regexp")
            .filter(|p| !p.is_empty())
            .map(|s| Pattern::new(s))
            .transpose()?;
        let pointer = opts
            .get("jsonpointer")
            .filter(|p| !p.is_empty() && pattern.is_none())
            .cloned();
        let decode_references = match opts
            .get("decodecharacterreference")
            .map(|value| value.trim())
        {
            Some("1") => 1,
            Some("2") => 2,
            Some("3") => 3,
            _ => 0,
        };
        let decode_code_points = opts
            .get("decodecodepoints")
            .is_some_and(|value| value.trim() == "1");
        let input = if let Some(name) = source.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            Input::Parent {
                name: name.to_ascii_lowercase(),
                pattern,
            }
        } else {
            let url = Url::parse(source)?;
            ensure!(
                matches!(url.scheme(), "file" | "http" | "https"),
                "unsupported WebParser protocol"
            );
            let user_agent = opts
                .get("useragent")
                .map(String::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(DEFAULT_USER_AGENT)
                .to_owned();
            let mut headers = Vec::new();
            for index in 1.. {
                let key = if index == 1 {
                    "header".to_owned()
                } else {
                    format!("header{index}")
                };
                let Some(raw) = opts.get(&key).filter(|value| !value.trim().is_empty()) else {
                    break;
                };
                if let Some((name, value)) = raw.split_once(':') {
                    let name = name.trim();
                    if !name.is_empty() {
                        headers.push((name.to_owned(), value.trim().to_owned()));
                    }
                }
            }
            let force_reload = opts
                .get("forcereload")
                .is_some_and(|value| value.trim() == "1")
                || opts.get("flags").is_some_and(|flags| {
                    flags
                        .split('|')
                        .any(|flag| flag.trim().eq_ignore_ascii_case("ForceReload"))
                });
            if force_reload {
                if !has_header(&headers, "cache-control") {
                    headers.push(("Cache-Control".into(), "no-cache".into()));
                }
                if !has_header(&headers, "pragma") {
                    headers.push(("Pragma".into(), "no-cache".into()));
                }
            }
            Input::Fetch(Arc::new(Request {
                url,
                pattern,
                json: pointer.is_some(),
                user_agent,
                headers,
            }))
        };
        let index = |key| {
            opts.get(key)
                .filter(|_| pointer.is_none())
                .map_or(Ok(0), |s| s.parse::<usize>())
        };
        let second = index("stringindex2")?;
        let index = index("stringindex")?;
        ensure!(
            index < 100 && second < 100,
            "StringIndex must be between 0 and 99"
        );
        let interval = opts
            .get("updaterate")
            .map_or(Ok(600), |s| s.parse::<u32>())?
            .max(1);
        Ok(Self {
            input,
            pointer,
            index,
            second,
            decode_references,
            decode_code_points,
            value: String::new(),
            error: opts.get("errorstring").cloned().unwrap_or_default(),
            remaining: 0,
            interval,
            ready: false,
        })
    }

    pub fn tick(&mut self) {
        if self.remaining == 0 {
            self.ready = true;
            self.remaining = self.interval;
        }
        self.remaining -= 1;
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.value = std::mem::take(&mut previous.value);
        self.remaining = previous.remaining.min(self.interval);
        if let (Input::Fetch(next), Input::Fetch(old)) = (&mut self.input, &previous.input)
            && next.url == old.url
            && next.json == old.json
            && next.user_agent == old.user_agent
            && next.headers == old.headers
            && next.pattern.as_ref().map(Pattern::as_str)
                == old.pattern.as_ref().map(Pattern::as_str)
        {
            *next = old.clone();
        }
    }

    pub fn refetch(&mut self) -> Result<()> {
        let Input::Fetch(request) = &mut self.input else {
            bail!("WebParser refetch requires a parent measure")
        };
        *request = Arc::new(request.as_ref().clone());
        self.remaining = 0;
        self.ready = false;
        Ok(())
    }

    pub fn take_request(&mut self, allow_web: bool) -> Option<Arc<Request>> {
        let Input::Fetch(request) = &self.input else {
            return None;
        };
        if !self.ready {
            return None;
        }
        self.ready = false;
        if !allow_web && request.url.scheme() != "file" {
            return None;
        }
        Some(request.clone())
    }

    pub fn owns(&self, request: &Arc<Request>) -> bool {
        matches!(&self.input,Input::Fetch(current) if Arc::ptr_eq(request,current))
    }

    pub fn parent(&self) -> Option<&str> {
        match &self.input {
            Input::Parent { name, .. } => Some(name),
            Input::Fetch(_) => None,
        }
    }

    pub fn apply_json<'a>(
        &mut self,
        data: Option<&'a serde_json::Value>,
    ) -> Option<&'a serde_json::Value> {
        let selected = match self.pointer.as_deref() {
            Some("1") => data,
            Some(pointer) => data.and_then(|value| value.pointer(pointer)),
            None => None,
        };
        self.value = match selected {
            None => self.error.clone(),
            Some(_) if self.pointer.as_deref() == Some("1") => String::new(),
            Some(serde_json::Value::String(text)) => self.decode_value(text),
            Some(value) => self.decode_value(&value.to_string()),
        };
        selected
    }

    pub fn apply(&mut self, data: Option<&[String]>) -> bool {
        let value = match &self.input {
            Input::Parent { pattern, .. } => {
                let value = data.and_then(|d| d.get(self.index));
                if let (Some(pattern), Some(value)) = (pattern, value) {
                    captures(Some(pattern), value)
                        .ok()
                        .and_then(|c| c.get(self.second).cloned())
                } else {
                    value.cloned()
                }
            }
            Input::Fetch(_) => data.and_then(|d| d.get(self.index)).cloned(),
        };
        let success = value.is_some();
        self.value = value
            .map(|value| self.decode_value(&value))
            .unwrap_or_else(|| self.error.clone());
        success
    }

    fn decode_value(&self, value: &str) -> String {
        let value = if self.decode_references == 0 {
            value.to_owned()
        } else {
            decode_character_references(value, self.decode_references)
        };
        if self.decode_code_points {
            decode_code_points(&value)
        } else {
            value
        }
    }
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
}

fn decode_character_references(input: &str, mode: u8) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.bytes().take(65).position(|byte| byte == b';') {
            let token_end = start + end + 2;
            let token = &rest[start..token_end];
            if let Some(decoded) = decode_entity(token, mode) {
                output.push_str(&decoded);
                rest = &rest[token_end..];
                continue;
            }
        }
        output.push('&');
        rest = after;
    }
    output.push_str(rest);
    output
}

fn decode_entity(token: &str, mode: u8) -> Option<String> {
    let body = token.strip_prefix('&')?.strip_suffix(';')?;
    if body.is_empty() || body.len() > 64 {
        return None;
    }
    if let Some(number) = body.strip_prefix('#') {
        if mode != 1 && mode != 2 {
            return None;
        }
        let value = if let Some(hex) = number
            .strip_prefix('x')
            .or_else(|| number.strip_prefix('X'))
        {
            if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        } else {
            if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            number.parse::<u32>().ok()?
        };
        let character = char::from_u32(value)?;
        if character == '\0' || (character < '\u{20}' && !character.is_ascii_whitespace()) {
            return None;
        }
        Some(character.to_string())
    } else {
        if mode != 1 && mode != 3 {
            return None;
        }
        if !body.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        let decoded = html_escape::decode_html_entities(token);
        (decoded.as_ref() != token).then(|| decoded.into_owned())
    }
}

fn decode_code_points(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        if bytes[index] == b'\\' {
            let digits = match bytes.get(index + 1) {
                Some(b'u') => 4,
                Some(b'U') => 8,
                _ => 0,
            };
            if digits > 0
                && let Some(raw) = input.get(index + 2..index + 2 + digits)
                && raw.bytes().all(|byte| byte.is_ascii_hexdigit())
                && let Ok(code) = u32::from_str_radix(raw, 16)
                && code <= 0xFFFF
                && let Some(character) = char::from_u32(code)
            {
                output.push(character);
                index += 2 + digits;
                continue;
            }
        }
        let character = input[index..].chars().next().expect("UTF-8 boundary");
        output.push(character);
        index += character.len_utf8();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn network_access_is_opt_in_and_rate_limits_requests() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("updaterate".into(), "2".into()),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert_eq!(request.user_agent, DEFAULT_USER_AGENT);
        web.tick();
        assert!(web.take_request(false).is_none());
        web.tick();
        assert!(web.take_request(true).is_none());
        web.tick();
        assert!(web.take_request(true).is_some());
        assert!(web.take_request(true).is_none());
        Ok(())
    }

    #[test]
    fn web_captures_accept_lookaround_backreferences_and_unmatched_groups() -> Result<()> {
        let pattern = Pattern::new(r"(?siU)(?<=<p>)(\w+)\s+\1(?:\s+(\d+))?(?=</p>)")?;
        assert_eq!(
            captures(Some(&pattern), "<p>Hello hello</p>")?,
            ["Hello hello", "Hello", ""],
        );
        let pattern = Pattern::new(r"(?<=\btemp=)(\d+)(?=\s*C)")?;
        assert_eq!(captures(Some(&pattern), "temp=24 C")?, ["24", "24"]);
        Ok(())
    }

    #[test]
    fn child_can_extract_nested_capture() -> Result<()> {
        let parent = captures(Some(&Pattern::new("name=(.*)")?), "name=temp:42")?;
        let mut child = Web::parse(&Options::from([
            ("url".into(), "[Weather]".into()),
            ("stringindex".into(), "1".into()),
            ("regexp".into(), r"temp:(\d+)".into()),
            ("stringindex2".into(), "1".into()),
        ]))?;
        assert_eq!(child.parent(), Some("weather"));
        assert!(child.apply(Some(&parent)));
        assert_eq!(child.value, "42");
        Ok(())
    }

    #[test]
    fn sends_user_agent_custom_headers_and_force_reload_headers() -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let length = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
            let body = "<title>Header OK</title>";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            request
        });
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/test")),
            ("useragent".into(), "Stellarmeter-Test/1.0".into()),
            ("header".into(), "X-Test: alpha".into()),
            ("header2".into(), "Accept: text/plain".into()),
            ("flags".into(), "ForceReload | NoCookies".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        let received = server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures, ["<title>Header OK</title>", "Header OK"]);
        let received = received.to_ascii_lowercase();
        assert!(received.starts_with("get /test http/1.1"));
        assert!(received.contains("user-agent: stellarmeter-test/1.0"));
        assert!(received.contains("x-test: alpha"));
        assert!(received.contains("accept: text/plain"));
        assert!(received.contains("cache-control: no-cache"));
        assert!(received.contains("pragma: no-cache"));

        let legacy = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("forcereload".into(), "1".into()),
        ]))?;
        let Input::Fetch(request) = &legacy.input else {
            panic!("expected fetch request");
        };
        assert!(has_header(&request.headers, "cache-control"));
        assert!(has_header(&request.headers, "pragma"));
        Ok(())
    }

    #[test]
    fn decodes_character_reference_modes_and_code_points() -> Result<()> {
        let input = r#"&lt;A&gt; &amp; &#65; &#x42; &quot; &hellip; \u0043 \U00000044 \U0001F600"#;
        for (mode, expected) in [
            (
                "0",
                r#"&lt;A&gt; &amp; &#65; &#x42; &quot; &hellip; C D \U0001F600"#,
            ),
            ("1", "<A> & A B \" … C D \\U0001F600"),
            ("2", "&lt;A&gt; &amp; A B &quot; &hellip; C D \\U0001F600"),
            ("3", "<A> & &#65; &#x42; \" … C D \\U0001F600"),
        ] {
            let mut web = Web::parse(&Options::from([
                ("url".into(), "[Parent]".into()),
                ("decodecharacterreference".into(), mode.into()),
                ("decodecodepoints".into(), "1".into()),
            ]))?;
            assert!(web.apply(Some(&[input.to_owned()])));
            assert_eq!(web.value, expected, "mode {mode}");
        }
        Ok(())
    }

    #[test]
    fn malformed_character_references_and_code_points_remain_unchanged() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("decodecharacterreference".into(), "1".into()),
            ("decodecodepoints".into(), "1".into()),
        ]))?;
        assert!(web.apply(Some(&[
            r#"&bogus; &#xZZ; &#x110000; \uD800 \u000é \u0041"#.into()
        ])));
        assert_eq!(web.value, r#"&bogus; &#xZZ; &#x110000; \uD800 \u000é A"#);
        Ok(())
    }
}
