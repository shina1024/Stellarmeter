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
            "http" | "https" => CLIENT
                .get(self.url.as_str())
                .call()?
                .body_mut()
                .with_config()
                .limit(LIMIT)
                .read_to_string()?,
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
            Input::Fetch(Arc::new(Request {
                url,
                pattern,
                json: pointer.is_some(),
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
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(value) => value.to_string(),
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
        self.value = value.unwrap_or_else(|| self.error.clone());
        success
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_access_is_opt_in_and_rate_limits_requests() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("updaterate".into(), "2".into()),
        ]))?;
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
}
