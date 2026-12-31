#[cfg(test)]
mod json_tests;
use super::string::NumberFormat;
use crate::ini::Options;
use crate::pattern::Pattern;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use ureq::{Agent, Proxy};
use url::Url;
use windows::Win32::Globalization::{
    CP_ACP, CP_UTF8, MB_ERR_INVALID_CHARS, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
};

const LIMIT: u64 = 4 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = "Rainmeter WebParser plugin";

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProxySetting {
    Auto,
    None,
    Custom(String),
}

impl ProxySetting {
    fn parse(value: Option<&str>) -> Self {
        match value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("/auto")
        {
            value if value.eq_ignore_ascii_case("/auto") => Self::Auto,
            value if value.eq_ignore_ascii_case("/none") => Self::None,
            value => Self::Custom(value.to_owned()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct AgentKey {
    proxy: Option<Proxy>,
    scheme: String,
    secure: bool,
    ignore_certificates: bool,
}

static AGENTS: OnceLock<Mutex<HashMap<AgentKey, Agent>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FetchFlags {
    force_reload: bool,
    resync: bool,
    no_cookies: bool,
    no_cache_write: bool,
    hyperlink: bool,
    temp_file: bool,
    ignore_http_redirect: bool,
    ignore_https_redirect: bool,
    pragma_no_cache: bool,
    no_auth: bool,
    secure: bool,
    ignore_cert_name: bool,
    ignore_cert_date: bool,
}

impl FetchFlags {
    fn parse(opts: &Options) -> Self {
        let mut flags = Self::default();
        let Some(raw) = opts.get("flags") else {
            return flags;
        };
        for token in raw.split('|') {
            match token.trim().to_ascii_lowercase().as_str() {
                "forcereload" => flags.force_reload = true,
                "resync" => flags.resync = true,
                "nocookies" => flags.no_cookies = true,
                "nocachewrite" => flags.no_cache_write = true,
                "hyperlink" => flags.hyperlink = true,
                "tempfile" => flags.temp_file = true,
                "ignorehttpredirect" => flags.ignore_http_redirect = true,
                "ignorehttpsredirect" => flags.ignore_https_redirect = true,
                "pragmanocache" => flags.pragma_no_cache = true,
                "noauth" => flags.no_auth = true,
                "secure" => flags.secure = true,
                "ignorecertname" => flags.ignore_cert_name = true,
                "ignorecertdate" => flags.ignore_cert_date = true,
                _ => {}
            }
        }
        flags
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyStatus {
    Updated,
    MissingSubstring,
    Unresolved,
    Error,
}

#[derive(Clone)]
pub struct Request {
    url: Url,
    pattern: Option<Pattern>,
    pub json: bool,
    user_agent: String,
    headers: Vec<(String, String)>,
    download: Option<DownloadTarget>,
    proxy: ProxySetting,
    flags: FetchFlags,
    code_page: u32,
    debug: i32,
    debug_file: Option<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
enum DownloadTarget {
    Temp,
    File(PathBuf),
}

pub enum Response {
    Captures(Vec<String>),
    Json(serde_json::Value),
    ParseError(anyhow::Error),
    Downloaded(String),
    DownloadError(anyhow::Error),
}

pub(crate) struct PendingResponse {
    response: Response,
    output: Option<Output>,
}

enum Output {
    Cache(tempfile::TempPath),
    File(tempfile::NamedTempFile, PathBuf),
}

impl Output {
    fn stage(root: &Path, path: &Path, bytes: &[u8]) -> Result<Self> {
        let root = root.canonicalize()?;
        let parent = path.parent().context("missing output folder")?;
        let existing = parent
            .ancestors()
            .find(|dir| dir.exists())
            .context("missing parent")?;
        ensure!(
            existing.canonicalize()?.starts_with(&root)
                && !path.components().any(|part| part == Component::ParentDir),
            "WebParser output must stay inside the skin folder"
        );
        let mut file = tempfile::NamedTempFile::new_in(&root)?;
        file.write_all(bytes)?;
        Ok(Self::File(file, path.to_owned()))
    }

    fn publish(self) -> Result<()> {
        match self {
            Self::Cache(path) => {
                path.keep()?;
            }
            Self::File(file, path) => {
                let parent = path.parent().context("missing output folder")?;
                fs::create_dir_all(parent)?;
                let root = file.path().parent().context("missing staging folder")?;
                ensure!(
                    parent.canonicalize()?.starts_with(root),
                    "WebParser output left skin folder"
                );
                file.persist(path)?;
            }
        }
        Ok(())
    }
}

impl PendingResponse {
    pub(crate) fn publish(self) -> Response {
        if let Some(output) = self.output
            && let Err(error) = output.publish()
        {
            if matches!(self.response, Response::Downloaded(_)) {
                return Response::DownloadError(error);
            }
            eprintln!("WebParser debug output: {error:#}");
        }
        self.response
    }
}

impl Request {
    fn plain(url: Url) -> Self {
        Self {
            url,
            pattern: None,
            json: false,
            user_agent: DEFAULT_USER_AGENT.into(),
            headers: Vec::new(),
            download: None,
            proxy: ProxySetting::Auto,
            flags: FetchFlags::default(),
            code_page: 0,
            debug: 0,
            debug_file: None,
        }
    }

    pub(super) fn http_bytes(raw: &str) -> Result<Vec<u8>> {
        let url = Url::parse(raw)?;
        ensure!(
            matches!(url.scheme(), "http" | "https"),
            "expected HTTP artwork URL"
        );
        Self::plain(url).read_bytes()
    }

    pub(crate) fn prepare(
        &self,
        permissions: stellarmeter_policy::Permissions,
        root: &Path,
    ) -> Result<PendingResponse> {
        ensure!(
            permissions.allow_web || self.url.scheme() == "file",
            "WebParser requires --allow-web"
        );
        if let Some(target) = &self.download {
            return Ok(
                match self.download_bytes(target, permissions.allow_write, root) {
                    Ok((path, output)) => PendingResponse {
                        response: Response::Downloaded(path),
                        output: Some(output),
                    },
                    Err(error) => PendingResponse {
                        response: Response::DownloadError(error),
                        output: None,
                    },
                },
            );
        }
        let bytes = self.read_bytes()?;
        let output = self.debug_file.as_ref().and_then(|path| {
            if !permissions.allow_write {
                eprintln!("WebParser debug output requires --allow-write");
                return None;
            }
            Output::stage(root, path, &bytes)
                .map_err(|error| eprintln!("WebParser debug output: {error:#}"))
                .ok()
        });
        let text = decode_text(&bytes, self.code_page, self.url.scheme() == "file");
        Ok(PendingResponse {
            response: self.parse(&text).unwrap_or_else(Response::ParseError),
            output,
        })
    }

    #[cfg(test)]
    pub(crate) fn fetch(&self) -> Result<Response> {
        Ok(self
            .prepare(
                stellarmeter_policy::Permissions {
                    allow_web: true,
                    ..Default::default()
                },
                Path::new("."),
            )?
            .publish())
    }

    pub fn is_download(&self) -> bool {
        self.download.is_some()
    }

    fn download_bytes(
        &self,
        target: &DownloadTarget,
        allow_write: bool,
        root: &Path,
    ) -> Result<(String, Output)> {
        ensure!(
            allow_write || matches!(target, DownloadTarget::Temp),
            "DownloadFile requires --allow-write"
        );
        let bytes = self.read_bytes()?;
        match target {
            DownloadTarget::Temp => {
                let path = write_temp(&self.url, &bytes)?;
                Ok((
                    path.to_string_lossy().into_owned(),
                    Output::Cache(tempfile::TempPath::try_from_path(path)?),
                ))
            }
            DownloadTarget::File(path) => Ok((
                path.to_string_lossy().into_owned(),
                Output::stage(root, path, &bytes)?,
            )),
        }
    }

    fn read_bytes(&self) -> Result<Vec<u8>> {
        match self.url.scheme() {
            "file" => {
                ensure!(
                    self.url.host_str().is_none_or(|host| host == "localhost"),
                    "file URL must refer to a local path"
                );
                let path = self
                    .url
                    .to_file_path()
                    .map_err(|_| anyhow::anyhow!("invalid file URL"))?;
                let mut bytes = Vec::new();
                File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 <= LIMIT, "file too large");
                Ok(bytes)
            }
            "http" | "https" => {
                let agent = self.agent()?;
                let url = self.request_url()?;
                let mut request = agent
                    .get(url.as_str())
                    .config()
                    .user_agent(self.user_agent.clone())
                    .build()
                    .header("User-Agent", self.user_agent.as_str());
                for (name, value) in &self.headers {
                    request = request.header(name.as_str(), value.as_str());
                }
                let bytes = request
                    .call()?
                    .body_mut()
                    .with_config()
                    .limit(LIMIT)
                    .read_to_vec()?;
                if self.flags.temp_file {
                    return spill_to_temp(bytes);
                }
                Ok(bytes)
            }
            _ => bail!("unsupported URL scheme"),
        }
    }

    fn request_url(&self) -> Result<Url> {
        let mut url = self.url.clone();
        if self.flags.no_auth && (!url.username().is_empty() || url.password().is_some()) {
            url.set_username("")
                .map_err(|()| anyhow::anyhow!("invalid URL user name"))?;
            url.set_password(None)
                .map_err(|()| anyhow::anyhow!("invalid URL password"))?;
        }
        if self.flags.secure && url.scheme() == "http" {
            url.set_scheme("https")
                .map_err(|()| anyhow::anyhow!("invalid secure URL"))?;
        }
        Ok(url)
    }

    fn agent(&self) -> Result<Agent> {
        let proxy = self.proxy()?;
        if self.flags.no_cookies {
            return self.build_agent(proxy);
        }
        let key = AgentKey {
            proxy: proxy.clone(),
            scheme: self.url.scheme().to_owned(),
            secure: self.flags.secure,
            ignore_certificates: self.flags.ignore_cert_name || self.flags.ignore_cert_date,
        };
        let agents = AGENTS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut agents = agents
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(agent) = agents.get(&key) {
            return Ok(agent.clone());
        }
        let agent = self.build_agent(proxy)?;
        agents.insert(key, agent.clone());
        Ok(agent)
    }

    fn proxy(&self) -> Result<Option<Proxy>> {
        match &self.proxy {
            ProxySetting::Auto => auto_proxy(&self.url),
            ProxySetting::None => Ok(None),
            ProxySetting::Custom(server) => build_proxy(server, "").map(Some),
        }
    }

    fn build_agent(&self, proxy: Option<Proxy>) -> Result<Agent> {
        let mut builder = Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .proxy(proxy)
            .user_agent(DEFAULT_USER_AGENT);
        if self.flags.secure {
            builder = builder.https_only(true);
        }
        if self.flags.ignore_cert_name || self.flags.ignore_cert_date {
            builder = builder.tls_config(
                ureq::tls::TlsConfig::builder()
                    .disable_verification(true)
                    .build(),
            );
        }
        Ok(builder.build().into())
    }

    fn parse(&self, text: &str) -> Result<Response> {
        if self.json {
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            Ok(Response::Json(serde_json::from_str(text)?))
        } else {
            Ok(Response::Captures(captures_with_debug(
                self.pattern.as_ref(),
                text,
                self.debug,
            )?))
        }
    }
}

fn auto_proxy(url: &Url) -> Result<Option<Proxy>> {
    let Ok(key) = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    else {
        return Ok(None);
    };
    if key.get_u32("ProxyEnable").unwrap_or(0) == 0 {
        return Ok(None);
    }
    let Ok(server) = key.get_string("ProxyServer") else {
        return Ok(None);
    };
    let Some(address) = select_proxy(&server, url.scheme()) else {
        return Ok(None);
    };
    let overrides = key.get_string("ProxyOverride").unwrap_or_default();
    Ok(Some(build_proxy(address, &overrides)?))
}

fn select_proxy<'a>(server: &'a str, scheme: &str) -> Option<&'a str> {
    let server = server.trim();
    if server.is_empty() {
        return None;
    }
    if !server.contains('=') {
        return Some(server);
    }
    let mut fallback = None;
    for entry in server.split(';') {
        let Some((protocol, address)) = entry.split_once('=') else {
            continue;
        };
        let address = address.trim();
        if address.is_empty() {
            continue;
        }
        if protocol.trim().eq_ignore_ascii_case(scheme) {
            return Some(address);
        }
        if protocol.trim().eq_ignore_ascii_case("http") {
            fallback = Some(address);
        }
    }
    fallback
}

fn build_proxy(address: &str, overrides: &str) -> Result<Proxy> {
    let proxy = Proxy::new(address).context("invalid proxy address")?;
    // Preserve WebParser's CONNECT behavior for plain HTTP since ureq 3.6.1.
    let mut builder = Proxy::builder(proxy.protocol())
        .host(proxy.host())
        .port(proxy.port())
        .force_tunnel(true);
    if let Some(username) = proxy.username() {
        builder = builder.username(username);
        if let Some(password) = proxy.password() {
            builder = builder.password(password);
        }
    }
    for entry in overrides.split(';') {
        let entry = entry.trim();
        if !entry.is_empty() && !entry.eq_ignore_ascii_case("<local>") {
            builder = builder.no_proxy(entry);
        }
    }
    builder.build().context("invalid proxy configuration")
}

#[cfg(test)]
fn captures(pattern: Option<&Pattern>, input: &str) -> Result<Vec<String>> {
    captures_with_debug(pattern, input, 0)
}

fn captures_with_debug(pattern: Option<&Pattern>, input: &str, debug: i32) -> Result<Vec<String>> {
    let Some(pattern) = pattern else {
        return Ok(vec![input.to_string()]);
    };
    let mut output = Vec::new();
    pattern.for_matches(input, |_, groups| {
        let mut bytes = 0;
        for index in 0..groups.len().min(150) {
            let text = groups.get(index)?.unwrap_or_default();
            bytes += text.len();
            ensure!(bytes <= LIMIT as usize * 3, "captured text too large");
            if debug != 0 {
                let preview: String = text.chars().take(256).collect();
                eprintln!("WebParser: Index {index:2}: {preview}");
            }
            output.push(text.to_owned());
        }
        Ok(false)
    })?;
    ensure!(!output.is_empty(), "RegExp did not match");
    Ok(output)
}

fn decode_text(bytes: &[u8], code_page: u32, local_file: bool) -> String {
    if local_file && matches!(code_page, 0 | 65001) {
        if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            return decode_multibyte(&bytes[3..], CP_UTF8, true).unwrap_or_default();
        }
        if bytes.starts_with(&[0xff, 0xfe]) {
            if !bytes.len().is_multiple_of(2) {
                return String::new();
            }
            return decode_utf16le(&bytes[2..]);
        }
        return decode_multibyte(bytes, CP_UTF8, true)
            .or_else(|_| decode_multibyte(bytes, CP_ACP, false))
            .unwrap_or_default();
    }
    if code_page == 1200 {
        let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
        return decode_utf16le(bytes);
    }
    let code_page = if code_page == 0 { CP_UTF8 } else { code_page };
    decode_multibyte(bytes, code_page, false).unwrap_or_default()
}

fn decode_multibyte(bytes: &[u8], code_page: u32, strict: bool) -> Result<String> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    let flags = if strict {
        MB_ERR_INVALID_CHARS
    } else {
        MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0)
    };
    // SAFETY: bytes remains live for the call and null output queries the required length.
    let len = unsafe { MultiByteToWideChar(code_page, flags, bytes, None) };
    if len <= 0 {
        bail!("invalid text for code page {code_page}");
    }
    let mut wide = vec![0_u16; len as usize];
    // SAFETY: wide has capacity len and bytes remains live for the call.
    let written = unsafe { MultiByteToWideChar(code_page, flags, bytes, Some(&mut wide)) };
    if written <= 0 {
        bail!("invalid text for code page {code_page}");
    }
    wide.truncate(written as usize);
    Ok(String::from_utf16(&wide)?)
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn temp_file_name(url: &Url) -> String {
    let raw = url.as_str();
    let end = raw.find(['?', '#']).unwrap_or(raw.len());
    let path = &raw[..end];
    let start = path.rfind('/').map_or(0, |index| index + 1);
    let mut name = path[start..].to_owned();
    for character in ['\\', '/', ':', '*', '?', '"', '<', '>', '|'] {
        name = name.replace(character, "_");
    }
    name = name
        .chars()
        .map(|character| {
            if character.is_control() {
                '_'
            } else {
                character
            }
        })
        .collect();
    let name = name.trim_end_matches([' ', '.']);
    if name.is_empty() || name == "." || name == ".." {
        "index".to_owned()
    } else {
        name.to_owned()
    }
}

fn write_temp(url: &Url, bytes: &[u8]) -> Result<PathBuf> {
    let directory = std::env::temp_dir().join("Rainmeter-Cache");
    fs::create_dir_all(&directory)?;
    let name = temp_file_name(url);
    let (stem, extension) = match name.rfind('.') {
        Some(index) => (&name[..index], &name[index..]),
        None => (name.as_str(), ""),
    };
    let mut serial = 0_u32;
    loop {
        let candidate = if serial == 0 {
            name.clone()
        } else {
            format!("{stem}_{serial}{extension}")
        };
        let path = directory.join(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error.into());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                serial = serial
                    .checked_add(1)
                    .context("too many cached WebParser downloads")?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn spill_to_temp(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let directory = std::env::temp_dir().join("Rainmeter-Cache");
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::NamedTempFile::new_in(&directory)?;
    file.write_all(&bytes)?;
    file.flush()?;
    Ok(fs::read(file.path())?)
}

enum Input {
    Idle,
    Parent {
        name: String,
        pattern: Option<Pattern>,
    },
    Template {
        name: String,
        template: String,
        request: Arc<Request>,
    },
    Fetch(Arc<Request>),
}

struct DownloadedFile {
    path: PathBuf,
    temporary: bool,
}

pub struct Web {
    input: Input,
    own_template: Option<Arc<Request>>,
    pointer: Option<String>,
    index: usize,
    second: usize,
    decode_references: u8,
    decode_code_points: bool,
    download: bool,
    download_file: Option<PathBuf>,
    pending_download: Option<Arc<Request>>,
    active_download: Option<Arc<Request>>,
    downloaded_file: Option<DownloadedFile>,
    download_error: bool,
    debug: i32,
    log_substring_errors: bool,
    number_format: NumberFormat,
    pub value: String,
    error: String,
    remaining: u32,
    interval: u32,
    ready: bool,
}

impl Web {
    #[cfg(test)]
    pub fn parse(opts: &Options) -> Result<Self> {
        Self::parse_in(opts, "WebParser")
    }

    pub fn parse_in(opts: &Options, section: &str) -> Result<Self> {
        let url_source = opts.get("url").context("WebParser requires URL")?;
        let pattern = opts
            .get("regexp")
            .filter(|p| !p.is_empty())
            .map(|s| Pattern::new(s))
            .transpose()?;
        let pointer = opts
            .get("jsonpointer")
            .filter(|p| !p.is_empty() && pattern.is_none())
            .cloned();
        let integer = |key: &str, default| -> i32 {
            opts.get(key)
                .map_or(default, |raw| super::string::read_int(raw, default))
        };
        let decode_references = match integer("decodecharacterreference", 0) {
            mode @ 1..=3 => mode as u8,
            _ => 0,
        };
        let decode_code_points = crate::section::enabled(opts, "decodecodepoints");
        let code_page = integer("codepage", 0) as u32;
        let debug = integer("debug", 0);
        let log_substring_errors = crate::section::enabled_or(opts, "logsubstringerrors", true);
        let flags = FetchFlags::parse(opts);
        let debug_file = (debug == 2).then(|| {
            let path = opts
                .get("debug2file")
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("WebParserDump.txt"));
            if path.is_absolute() {
                path
            } else if let Some(skin) = opts.get("$skinpath") {
                Path::new(skin).join(path)
            } else {
                path
            }
        });
        let number_format = NumberFormat::parse(opts, section)?;
        let download = crate::section::enabled(opts, "download");
        let mut download_file = download
            .then(|| {
                opts.get("downloadfile")
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .flatten();
        if let (Some(folder), Some(file)) = (
            opts.get("$downloadfolder").map(PathBuf::from),
            download_file.as_mut(),
        ) {
            *file = confined_download_path(&folder, file.as_path())?;
        }
        let direct_download = download && pattern.is_none() && pointer.is_none();
        let target = download_file.as_ref().map_or(DownloadTarget::Temp, |path| {
            DownloadTarget::File(path.clone())
        });
        let build_request = |url: Url,
                             pattern: Option<Pattern>,
                             download_target: Option<DownloadTarget>|
         -> Result<Request> {
            let user_agent = opts
                .get("useragent")
                .map(String::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    opts.get("$webparseruseragent")
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                })
                .unwrap_or(DEFAULT_USER_AGENT)
                .to_owned();
            let proxy = ProxySetting::parse(
                opts.get("proxyserver")
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        opts.get("$webparserproxyserver")
                            .map(String::as_str)
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                    }),
            );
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
            let force_reload = crate::section::enabled(opts, "forcereload") || flags.force_reload;
            if force_reload && !has_header(&headers, "cache-control") {
                headers.push(("Cache-Control".into(), "no-cache".into()));
            }
            if (force_reload || flags.pragma_no_cache) && !has_header(&headers, "pragma") {
                headers.push(("Pragma".into(), "no-cache".into()));
            }
            if flags.resync
                && !force_reload
                && !flags.pragma_no_cache
                && !has_header(&headers, "cache-control")
            {
                headers.push(("Cache-Control".into(), "max-age=0".into()));
            }
            Ok(Request {
                url,
                pattern,
                json: pointer.is_some(),
                user_agent,
                headers,
                download: download_target,
                proxy,
                flags,
                code_page,
                debug,
                debug_file: debug_file.clone(),
            })
        };
        let (input, own_template) = if url_source.trim().is_empty() {
            (Input::Idle, None)
        } else if let Some(name) = url_source
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .filter(|name| !name.contains(['[', ']']))
        {
            (
                Input::Parent {
                    name: name.to_ascii_lowercase(),
                    pattern,
                },
                None,
            )
        } else if let Some((name, _, _)) = bracket_reference(url_source) {
            let url = Url::parse(url_source)?;
            ensure!(
                matches!(url.scheme(), "file" | "http" | "https"),
                "unsupported WebParser protocol"
            );
            let name = name.to_ascii_lowercase();
            if pattern.is_some() || pointer.is_some() {
                let template = Arc::new(build_request(url, None, None)?);
                (Input::Parent { name, pattern }, Some(template))
            } else {
                let template = Arc::new(build_request(url, None, None)?);
                (
                    Input::Template {
                        name,
                        template: url_source.to_owned(),
                        request: template,
                    },
                    None,
                )
            }
        } else if url_source.contains('[') {
            (Input::Idle, None)
        } else {
            let url = Url::parse(url_source)?;
            ensure!(
                matches!(url.scheme(), "file" | "http" | "https"),
                "unsupported WebParser protocol"
            );
            let request = Arc::new(build_request(
                url,
                pattern,
                direct_download.then(|| target.clone()),
            )?);
            (Input::Fetch(request), None)
        };
        let index = |key| -> usize {
            if pointer.is_none() {
                integer(key, 0).max(0) as usize
            } else {
                0
            }
        };
        let second = index("stringindex2");
        let index = index("stringindex");
        let interval = (integer("updaterate", 600) as u32).max(1);
        Ok(Self {
            input,
            own_template,
            pointer,
            index,
            second,
            decode_references,
            decode_code_points,
            download,
            download_file,
            pending_download: None,
            active_download: None,
            downloaded_file: None,
            download_error: false,
            debug,
            log_substring_errors,
            number_format,
            value: String::new(),
            error: opts.get("errorstring").cloned().unwrap_or_default(),
            remaining: 0,
            interval,
            ready: false,
        })
    }

    pub fn tick(&mut self) {
        if matches!(self.input, Input::Idle) {
            return;
        }
        if self.remaining == 0 {
            self.ready = true;
            self.remaining = self.interval;
        }
        self.remaining -= 1;
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.value = std::mem::take(&mut previous.value);
        if !matches!(self.input, Input::Idle) {
            self.remaining = previous.remaining.min(self.interval);
        }
        let same_download =
            self.download == previous.download && self.download_file == previous.download_file;
        if same_download {
            self.downloaded_file = previous.downloaded_file.take();
        } else if previous
            .downloaded_file
            .as_ref()
            .is_some_and(|file| file.temporary)
        {
            self.value.clear();
        }
        let same_fetch = if let (Input::Fetch(next), Input::Fetch(old)) =
            (&mut self.input, &previous.input)
            && next.url == old.url
            && next.json == old.json
            && next.user_agent == old.user_agent
            && next.headers == old.headers
            && next.download == old.download
            && next.proxy == old.proxy
            && next.flags == old.flags
            && next.code_page == old.code_page
            && next.debug == old.debug
            && next.debug_file == old.debug_file
            && next.pattern.as_ref().map(Pattern::as_str)
                == old.pattern.as_ref().map(Pattern::as_str)
        {
            *next = old.clone();
            true
        } else {
            false
        };
        let same_parent = match (&self.input, &previous.input) {
            (
                Input::Parent {
                    name: next_name,
                    pattern: next_pattern,
                },
                Input::Parent {
                    name: old_name,
                    pattern: old_pattern,
                },
            ) => {
                next_name == old_name
                    && next_pattern.as_ref().map(Pattern::as_str)
                        == old_pattern.as_ref().map(Pattern::as_str)
            }
            (
                Input::Template {
                    name: next_name,
                    template: next_template,
                    ..
                },
                Input::Template {
                    name: old_name,
                    template: old_template,
                    ..
                },
            ) => next_name == old_name && next_template == old_template,
            _ => false,
        };
        let same_template = match (&self.own_template, &previous.own_template) {
            (Some(next), Some(old)) => next.url == old.url,
            (None, None) => true,
            _ => false,
        };
        if same_download && same_template && (same_fetch || same_parent) {
            self.pending_download = previous.pending_download.take();
            self.active_download = previous.active_download.take();
        }
    }

    pub fn refetch(&mut self) -> Result<()> {
        if let Input::Fetch(request) = &mut self.input {
            *request = Arc::new(request.as_ref().clone());
        }
        self.pending_download = None;
        self.active_download = None;
        self.download_error = false;
        self.remaining = 0;
        self.ready = false;
        Ok(())
    }

    pub fn reset(&mut self) {
        if let Input::Fetch(request) = &mut self.input {
            *request = Arc::new(request.as_ref().clone());
        }
        self.value.clear();
        self.pending_download = None;
        self.active_download = None;
        self.download_error = false;
        self.downloaded_file = None;
    }

    pub fn take_request(&mut self, allow_web: bool) -> Option<Arc<Request>> {
        if let Some(request) = self.pending_download.take() {
            if !allow_web && request.url.scheme() != "file" {
                return None;
            }
            self.active_download = Some(request.clone());
            return Some(request);
        }
        if self.active_download.is_some() {
            return None;
        }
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
        matches!(&self.input, Input::Fetch(current) if Arc::ptr_eq(request, current))
            || self
                .active_download
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(request, active))
    }

    pub fn download_enabled(&self) -> bool {
        self.download
    }

    pub fn number(&self) -> f64 {
        self.number_format.convert(&self.value)
    }

    pub fn take_download_error(&mut self) -> bool {
        std::mem::take(&mut self.download_error)
    }

    pub fn parent(&self) -> Option<&str> {
        match &self.input {
            Input::Parent { name, .. } => Some(name),
            Input::Template { .. } | Input::Fetch(_) | Input::Idle => None,
        }
    }

    pub fn references(&self, name: &str) -> bool {
        match &self.input {
            Input::Parent { name: parent, .. } | Input::Template { name: parent, .. } => {
                parent.eq_ignore_ascii_case(name)
            }
            Input::Fetch(_) | Input::Idle => false,
        }
    }

    pub fn logs_substring_errors(&self) -> bool {
        self.log_substring_errors
    }

    pub fn parses_self(&self) -> bool {
        match &self.input {
            Input::Idle => false,
            Input::Fetch(_) => true,
            Input::Parent { pattern, .. } => pattern.is_some() || self.pointer.is_some(),
            Input::Template { .. } => false,
        }
    }

    #[cfg(test)]
    pub fn apply_json<'a>(
        &mut self,
        data: Option<&'a serde_json::Value>,
    ) -> Option<&'a serde_json::Value> {
        self.apply_json_capture(data, None).0
    }

    pub fn apply_json_capture<'a>(
        &mut self,
        data: Option<&'a serde_json::Value>,
        template: Option<&Request>,
    ) -> (Option<&'a serde_json::Value>, ApplyStatus) {
        let is_root = self.parent().is_none();
        let selected = match self.pointer.as_deref() {
            Some("1") => data,
            Some(pointer) => data.and_then(|value| value.pointer(pointer)),
            None => None,
        };
        let status =
            if data.is_none() || (self.pointer.as_deref() != Some("1") && selected.is_none()) {
                if is_root {
                    ApplyStatus::Error
                } else {
                    ApplyStatus::Unresolved
                }
            } else {
                ApplyStatus::Updated
            };
        if status == ApplyStatus::Updated {
            let value = match selected {
                Some(_) if self.pointer.as_deref() == Some("1") => String::new(),
                Some(serde_json::Value::String(text)) => self.decode_value(text),
                Some(value) => self.decode_value(&value.to_string()),
                None => String::new(),
            };
            if self.download {
                if !value.is_empty() {
                    self.queue_download(&value, template);
                }
            } else {
                self.value = value;
            }
        } else if !self.download {
            self.value = self.error.clone();
        }
        (selected, status)
    }

    #[cfg(test)]
    pub fn apply(&mut self, data: Option<&[String]>) -> bool {
        let log = self.log_substring_errors;
        self.apply_capture(data, None, log) == ApplyStatus::Updated
    }

    pub fn apply_capture(
        &mut self,
        data: Option<&[String]>,
        template: Option<&Request>,
        parent_log_substring_errors: bool,
    ) -> ApplyStatus {
        let template_input = match &self.input {
            Input::Template {
                name,
                template,
                request,
            } => Some((name.clone(), template.clone(), request.clone())),
            _ => None,
        };
        if let Some((name, source, request)) = template_input {
            let Some(data) = data else {
                return self.apply_status(None, ApplyStatus::Unresolved, template);
            };
            let Some(raw) = data.get(self.index) else {
                if parent_log_substring_errors {
                    eprintln!("WebParser: Not enough substrings");
                }
                return self.apply_status(None, ApplyStatus::MissingSubstring, template);
            };
            let Some(value) = substitute_reference(&source, &name, raw) else {
                return self.apply_status(None, ApplyStatus::Unresolved, template);
            };
            return self.apply_status(Some(value), ApplyStatus::Updated, Some(request.as_ref()));
        }
        if self.pointer.is_some() && matches!(&self.input, Input::Parent { pattern: None, .. }) {
            let Some(data) = data else {
                return self.apply_status(None, ApplyStatus::Unresolved, template);
            };
            let Some(raw) = data.get(self.index) else {
                if parent_log_substring_errors {
                    eprintln!("WebParser: Not enough substrings");
                }
                return self.apply_status(None, ApplyStatus::MissingSubstring, template);
            };
            let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
            return match serde_json::from_str::<serde_json::Value>(raw) {
                Ok(value) => {
                    let (_, status) = self.apply_json_capture(Some(&value), template);
                    if status == ApplyStatus::Unresolved {
                        ApplyStatus::Error
                    } else {
                        status
                    }
                }
                Err(_) => {
                    if !self.download {
                        self.value = self.error.clone();
                    }
                    ApplyStatus::Error
                }
            };
        }
        let (value, status) = match &self.input {
            Input::Idle => return ApplyStatus::Unresolved,
            Input::Template { .. } => unreachable!("template input handled above"),
            Input::Parent { pattern, .. } => {
                let Some(data) = data else {
                    return self.apply_status(None, ApplyStatus::Unresolved, template);
                };
                let Some(raw) = data.get(self.index) else {
                    if parent_log_substring_errors {
                        eprintln!("WebParser: Not enough substrings");
                    }
                    return self.apply_status(None, ApplyStatus::MissingSubstring, template);
                };
                if let Some(pattern) = pattern {
                    match captures_with_debug(Some(pattern), raw, self.debug) {
                        Ok(captures) => match captures.get(self.second).cloned() {
                            Some(value) => (Some(value), ApplyStatus::Updated),
                            None => {
                                if self.log_substring_errors {
                                    eprintln!("WebParser: Not enough substrings");
                                }
                                (None, ApplyStatus::MissingSubstring)
                            }
                        },
                        Err(_) => (None, ApplyStatus::Error),
                    }
                } else {
                    (Some(raw.clone()), ApplyStatus::Updated)
                }
            }
            Input::Fetch(_) => {
                let Some(data) = data else {
                    return self.apply_status(None, ApplyStatus::Error, template);
                };
                match data.get(self.index).cloned() {
                    Some(value) => (Some(value), ApplyStatus::Updated),
                    None => {
                        if self.log_substring_errors {
                            eprintln!("WebParser: Not enough substrings");
                        }
                        (None, ApplyStatus::MissingSubstring)
                    }
                }
            }
        };
        self.apply_status(value, status, template)
    }

    fn apply_status(
        &mut self,
        value: Option<String>,
        status: ApplyStatus,
        template: Option<&Request>,
    ) -> ApplyStatus {
        match status {
            ApplyStatus::Updated => {
                let value = self.decode_value(value.as_deref().unwrap_or_default());
                if self.download {
                    self.queue_download(&value, template);
                } else {
                    self.value = value;
                }
            }
            ApplyStatus::MissingSubstring => {
                self.value.clear();
                if self.download {
                    self.clear_temporary_download();
                }
            }
            ApplyStatus::Unresolved | ApplyStatus::Error => {
                if !self.download {
                    self.value = self.error.clone();
                }
            }
        }
        status
    }

    pub fn finish_download(&mut self, job: &Arc<Request>, path: String) {
        let temporary = self.download_file.is_none();
        let next = PathBuf::from(&path);
        if let Some(previous) = self.downloaded_file.replace(DownloadedFile {
            path: next.clone(),
            temporary,
        }) && previous.temporary
            && previous.path != next
        {
            let _ = fs::remove_file(previous.path);
        }
        self.value = path;
        self.download_error = false;
        if self
            .active_download
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            self.active_download = None;
        }
    }

    pub fn fail_download(&mut self, job: &Arc<Request>) {
        if self
            .active_download
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            self.active_download = None;
        }
        self.clear_temporary_download();
    }

    fn queue_download(&mut self, raw: &str, template: Option<&Request>) {
        let result = match self.own_template.as_deref().or(template) {
            Some(template) => self.download_request(raw, template),
            None => self.download_request_default(raw),
        };
        match result {
            Ok(request) => {
                self.download_error = false;
                self.active_download = None;
                self.pending_download = Some(Arc::new(request));
            }
            Err(error) => {
                eprintln!("WebParser download: {error:#}");
                self.download_error = true;
                self.active_download = None;
                self.pending_download = None;
                self.clear_temporary_download();
            }
        }
    }

    fn download_request(&self, raw: &str, template: &Request) -> Result<Request> {
        let url = resolve_download_url(&template.url, raw)?;
        Ok(Request {
            url,
            pattern: None,
            json: false,
            user_agent: template.user_agent.clone(),
            headers: template.headers.clone(),
            download: Some(self.download_target()),
            proxy: template.proxy.clone(),
            flags: template.flags,
            code_page: template.code_page,
            debug: 0,
            debug_file: None,
        })
    }

    fn download_request_default(&self, raw: &str) -> Result<Request> {
        let raw = raw.trim();
        ensure!(!raw.is_empty(), "download URL is empty");
        let url = Url::parse(raw)?;
        ensure!(
            matches!(url.scheme(), "file" | "http" | "https"),
            "unsupported download protocol"
        );
        Ok(Request {
            download: Some(self.download_target()),
            ..Request::plain(url)
        })
    }

    fn download_target(&self) -> DownloadTarget {
        self.download_file
            .as_ref()
            .map_or(DownloadTarget::Temp, |path| {
                DownloadTarget::File(path.clone())
            })
    }

    fn clear_temporary_download(&mut self) {
        if self.download_file.is_none() {
            self.value.clear();
            self.remove_downloaded_file();
        }
    }

    fn remove_downloaded_file(&mut self) {
        if let Some(previous) = self.downloaded_file.take()
            && previous.temporary
        {
            let _ = fs::remove_file(previous.path);
        }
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

impl Drop for Web {
    fn drop(&mut self) {
        self.remove_downloaded_file();
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                output.pop();
            }
            Component::CurDir => {}
            component => output.push(component.as_os_str()),
        }
    }
    output
}

fn confined_download_path(folder: &Path, target: &Path) -> Result<PathBuf> {
    let folder = normalize_path(folder);
    let target = if target.is_absolute() {
        target.to_owned()
    } else {
        folder.join(target)
    };
    let target = normalize_path(&target);
    ensure!(
        target.starts_with(&folder) && target != folder,
        "DownloadFile must stay within the skin folder"
    );
    Ok(target)
}

fn resolve_download_url(base: &Url, raw: &str) -> Result<Url> {
    let raw = raw.trim();
    ensure!(!raw.is_empty(), "download URL is empty");
    let url = match Url::parse(raw) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) => base.join(raw)?,
        Err(error) => return Err(error.into()),
    };
    ensure!(
        matches!(url.scheme(), "file" | "http" | "https"),
        "unsupported download protocol"
    );
    Ok(url)
}

fn bracket_reference(source: &str) -> Option<(&str, usize, usize)> {
    let mut offset = 0;
    while let Some(relative) = source[offset..].find('[') {
        let start = offset + relative;
        let name_start = start + 1;
        let relative_end = source[name_start..].find(']')?;
        let name_end = name_start + relative_end;
        let name = &source[name_start..name_end];
        if !name.is_empty() && !name.contains('[') {
            return Some((name, start, name_end - start + 1));
        }
        offset = name_start;
    }
    None
}

fn substitute_reference(template: &str, name: &str, value: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let mut offset = 0;
    while let Some(relative) = template[offset..].find('[') {
        let start = offset + relative;
        let name_start = start + 1;
        let name_end = name_start.checked_add(name.len())?;
        if template
            .get(name_start..name_end)
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
            && template.as_bytes().get(name_end) == Some(&b']')
        {
            let mut output =
                String::with_capacity(template.len() - (name_end + 1 - start) + value.len());
            output.push_str(&template[..start]);
            output.push_str(value);
            output.push_str(&template[name_end + 1..]);
            return Some(output);
        }
        offset = name_start;
    }
    None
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

    fn serve_once(
        body: Vec<u8>,
        status: &'static str,
    ) -> Result<(std::net::SocketAddr, thread::JoinHandle<()>)> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        });
        Ok((address, server))
    }

    fn read_http_head(stream: &mut std::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            let length = stream.read(&mut buffer).unwrap();
            if length == 0 {
                break;
            }
            data.extend_from_slice(&buffer[..length]);
            if data.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        String::from_utf8_lossy(&data).into_owned()
    }

    #[test]
    fn integer_formulas_select_and_decode_captures() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("stringindex".into(), "(3-2)".into()),
            ("stringindex2".into(), "-2".into()),
            ("updaterate".into(), "(2*4)".into()),
            ("decodecharacterreference".into(), "(1+1)".into()),
            ("decodecodepoints".into(), "-1".into()),
            ("logsubstringerrors".into(), "(0)".into()),
            ("codepage".into(), "(65000+1)".into()),
        ]))?;
        assert_eq!(web.second, 0);
        assert_eq!(web.interval, 8);
        assert!(!web.log_substring_errors);
        assert!(web.apply(Some(&["ignore".into(), r"&#65;&amp;\u0042".into()])));
        assert_eq!(web.value, "A&amp;B");
        Ok(())
    }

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
    fn legacy_force_reload_respects_syntax_version_and_explicit_flags() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Skin.ini");
        for (syntax, flags, reload) in [(1, "", true), (2, "", false), (2, "ForceReload", true)] {
            fs::write(
                &path,
                format!(
                    "[Rainmeter]\nSyntaxVersion={syntax}\n[Feed]\nMeasure=WebParser\nURL=https://example.invalid/\nForceReload=(2)\nFlags={flags}"
                ),
            )?;
            let ini = crate::ini::Ini::load(&path, None)?;
            let web = Web::parse(&ini.resolve("feed")?)?;
            let Input::Fetch(request) = &web.input else {
                panic!("expected request")
            };
            assert_eq!(has_header(&request.headers, "pragma"), reload);
            assert_eq!(
                request
                    .headers
                    .iter()
                    .any(|(key, value)| key.eq_ignore_ascii_case("cache-control")
                        && value == "no-cache"),
                reload
            );
        }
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
    fn resync_and_temp_file_flags_apply_to_http_fetch() -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_http_head(&mut stream);
            let body = "<title>Temp OK</title>";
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
            ("url".into(), format!("http://{address}/temp")),
            ("flags".into(), "Resync | TempFile".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        let received = server.join().unwrap().to_ascii_lowercase();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures, ["<title>Temp OK</title>", "Temp OK"]);
        assert!(received.contains("cache-control: max-age=0"));
        Ok(())
    }

    #[test]
    fn persists_cookies_between_requests_and_honors_no_cookies() -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for index in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                requests.push(read_http_head(&mut stream));
                let body = format!("response {index}");
                let set_cookie = match index {
                    0 => "Set-Cookie: session=abc; Path=/\r\n",
                    2 => "Set-Cookie: blocked=1; Path=/\r\n",
                    _ => "",
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n{set_cookie}\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            requests
        });
        let url = Url::parse(&format!("http://localhost:{}/cookie", address.port()))?;

        let mut first = Request::plain(url.clone());
        first.proxy = ProxySetting::None;
        first.read_bytes()?;

        let mut second = Request::plain(url.clone());
        second.proxy = ProxySetting::None;
        second.user_agent = "Other Agent/1.0".into();
        second.read_bytes()?;

        let mut third = Request::plain(url.clone());
        third.proxy = ProxySetting::None;
        third.flags.no_cookies = true;
        third.read_bytes()?;

        let mut fourth = Request::plain(url);
        fourth.proxy = ProxySetting::None;
        fourth.read_bytes()?;

        let requests = server.join().unwrap();
        let lower: Vec<_> = requests
            .iter()
            .map(|request| request.to_ascii_lowercase())
            .collect();
        assert!(!lower[0].contains("\r\ncookie:"));
        assert!(lower[1].contains("\r\ncookie: session=abc"));
        assert!(!lower[2].contains("\r\ncookie:"));
        assert!(lower[3].contains("\r\ncookie: session=abc"));
        assert!(!lower[3].contains("blocked=1"));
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

    #[test]
    fn local_output_requires_write_and_stale_responses_leave_no_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let source = root.join("source.txt");
        let target = root.join("saved.txt");
        fs::write(&source, "old")?;
        let mut request = Request::plain(Url::from_file_path(&source).unwrap());
        request.download = Some(DownloadTarget::File(target.clone()));
        let denied = stellarmeter_policy::Permissions::default();
        let allowed = stellarmeter_policy::Permissions {
            allow_write: true,
            ..denied
        };
        assert!(matches!(
            request.prepare(denied, root)?.publish(),
            Response::DownloadError(_)
        ));
        assert!(!target.exists());
        let stale = request.prepare(allowed, root)?;
        fs::write(&source, "new")?;
        assert!(matches!(
            request.prepare(allowed, root)?.publish(),
            Response::Downloaded(_)
        ));
        drop(stale);
        assert_eq!(fs::read(&target)?, b"new");
        request.download = Some(DownloadTarget::Temp);
        let cached = request.prepare(denied, root)?;
        let Response::Downloaded(path) = &cached.response else {
            panic!("missing cache")
        };
        let path = PathBuf::from(path);
        assert!(path.is_file());
        drop(cached);
        assert!(!path.exists());
        request.download = None;
        request.debug = 2;
        request.debug_file = Some(target.clone());
        fs::write(&source, "debug")?;
        request.prepare(denied, root)?.publish();
        drop(request.prepare(allowed, root)?);
        assert_eq!(fs::read(&target)?, b"new");
        let other = tempfile::tempdir()?;
        let outside = other.path().join("dump.txt");
        request.debug_file = Some(outside.clone());
        request.prepare(allowed, root)?.publish();
        assert!(!outside.exists());
        assert_eq!(fs::read_dir(root)?.count(), 2);
        Ok(())
    }

    #[test]
    fn downloads_http_bytes_to_downloadfile_and_returns_path() -> Result<()> {
        let bytes = vec![0, 1, 2, 127, 128, 255];
        let (address, server) = serve_once(bytes.clone(), "200 OK")?;
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("nested").join("image.bin");
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/image.bin")),
            ("download".into(), "1".into()),
            ("downloadfile".into(), target.to_string_lossy().into_owned()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        assert!(request.is_download());
        let permissions = stellarmeter_policy::Permissions {
            allow_web: true,
            allow_write: true,
            ..Default::default()
        };
        let pending = request.prepare(permissions, directory.path())?;
        assert!(!target.exists());
        let response = pending.publish();
        server.join().unwrap();
        let Response::Downloaded(path) = response else {
            panic!("expected downloaded file");
        };
        assert_eq!(PathBuf::from(path), target);
        assert_eq!(fs::read(&target)?, bytes);
        Ok(())
    }

    #[test]
    fn downloads_without_downloadfile_to_temp_cache() -> Result<()> {
        let bytes = b"cached image bytes".to_vec();
        let (address, server) = serve_once(bytes.clone(), "200 OK")?;
        let unique = format!(
            "webparser-download-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/{unique}?v=1")),
            ("download".into(), "1".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Downloaded(path) = response else {
            panic!("expected downloaded file");
        };
        let path = PathBuf::from(path);
        let cache = std::env::temp_dir().join("Rainmeter-Cache");
        assert_eq!(path.parent(), Some(cache.as_path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(unique.as_str())
        );
        assert_eq!(fs::read(&path)?, bytes);
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn reset_clears_download_path_without_deleting_cached_file() -> Result<()> {
        let bytes = b"cached image bytes".to_vec();
        let (address, server) = serve_once(bytes, "200 OK")?;
        let unique = format!(
            "webparser-reset-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/{unique}")),
            ("download".into(), "1".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Downloaded(path) = response else {
            panic!("expected downloaded file");
        };
        let path = PathBuf::from(path);
        web.finish_download(&request, path.to_string_lossy().into_owned());
        assert!(path.exists());
        web.reset();
        assert!(web.value.is_empty());
        assert!(path.exists());
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn decodes_http_responses_with_codepage_and_utf16() -> Result<()> {
        let (address, server) = serve_once(b"<title>caf\xe9</title>".to_vec(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/latin")),
            ("codepage".into(), "1252".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "café");

        let mut wide = vec![0xff, 0xfe];
        for unit in "<title>東京</title>".encode_utf16() {
            wide.extend_from_slice(&unit.to_le_bytes());
        }
        let (address, server) = serve_once(wide, "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/utf16")),
            ("codepage".into(), "1200".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "東京");
        let fallback = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("codepage".into(), "invalid".into()),
            ("debug".into(), "-1".into()),
            ("stringindex".into(), "150".into()),
        ]))?;
        let Input::Fetch(request) = &fallback.input else {
            panic!("expected fetch request");
        };
        assert_eq!(request.code_page, 0);
        assert_eq!(fallback.debug, -1);
        assert_eq!(fallback.index, 150);
        Ok(())
    }

    #[test]
    fn decodes_file_urls_with_bom_and_explicit_codepage() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let utf16 = directory.path().join("utf16.txt");
        let mut bytes = vec![0xff, 0xfe];
        for unit in "東京".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&utf16, bytes)?;
        let url = Url::from_file_path(&utf16).map_err(|()| anyhow::anyhow!("file URL"))?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), url.to_string()),
            ("regexp".into(), "(.*)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(false).context("request")?;
        let Response::Captures(captures) = request.fetch()? else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "東京");

        let latin = directory.path().join("latin.txt");
        fs::write(&latin, b"caf\xe9")?;
        let url = Url::from_file_path(&latin).map_err(|()| anyhow::anyhow!("file URL"))?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), url.to_string()),
            ("codepage".into(), "1252".into()),
            ("regexp".into(), "(.*)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(false).context("request")?;
        let Response::Captures(captures) = request.fetch()? else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "café");
        Ok(())
    }

    #[test]
    fn debug_mode_two_dumps_raw_response_and_uses_debug2file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let logs = directory.path().join("logs");
        fs::create_dir_all(&logs)?;
        let body = vec![0x00, 0xff, 0x80, 0x41, 0x42];
        let (address, server) = serve_once(body.clone(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/dump")),
            ("debug".into(), "2".into()),
            ("debug2file".into(), "logs/dump.bin".into()),
            (
                "$skinpath".into(),
                directory.path().to_string_lossy().into_owned(),
            ),
            ("regexp".into(), "AB".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let _ = request
            .prepare(
                stellarmeter_policy::Permissions {
                    allow_web: true,
                    allow_write: true,
                    ..Default::default()
                },
                directory.path(),
            )?
            .publish();
        server.join().unwrap();
        assert_eq!(fs::read(logs.join("dump.bin"))?, body);

        let (address, server) = serve_once(b"hello".to_vec(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/dump2")),
            ("debug".into(), "2".into()),
            (
                "$skinpath".into(),
                directory.path().to_string_lossy().into_owned(),
            ),
            ("regexp".into(), "(hello)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let _ = request
            .prepare(
                stellarmeter_policy::Permissions {
                    allow_web: true,
                    allow_write: true,
                    ..Default::default()
                },
                directory.path(),
            )?
            .publish();
        server.join().unwrap();
        assert_eq!(
            fs::read(directory.path().join("WebParserDump.txt"))?,
            b"hello"
        );
        Ok(())
    }

    #[test]
    fn number_conversion_format_uses_numeric_prefix_and_defaults_invalid_mode() -> Result<()> {
        let mut web = Web::parse(&Options::from([("url".into(), "[Parent]".into())]))?;
        assert!(web.apply(Some(&[" -12.5 ms".into()])));
        assert_eq!(web.number(), -12.5);
        let locale = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("numberconversionformat".into(), "Locale".into()),
        ]))?;
        assert_eq!(locale.number(), 0.);
        let mut invalid = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("numberconversionformat".into(), "Bogus".into()),
        ]))?;
        assert!(invalid.apply(Some(&["0x10".into()])));
        assert_eq!(invalid.number(), 16.);
        Ok(())
    }

    #[test]
    fn global_user_agent_proxy_and_flags_apply_to_requests() -> Result<()> {
        let web = Web::parse(&Options::from([
            ("url".into(), "http://user:pass@example.invalid/page".into()),
            ("$webparseruseragent".into(), "Global Agent/1.0".into()),
            ("$webparserproxyserver".into(), "/none".into()),
            (
                "flags".into(),
                "PragmaNoCache | NoAuth | Secure | IgnoreCertName".into(),
            ),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert_eq!(request.user_agent, "Global Agent/1.0");
        assert_eq!(request.proxy, ProxySetting::None);
        assert!(request.flags.pragma_no_cache);
        assert!(request.flags.no_auth);
        assert!(request.flags.secure);
        assert!(request.flags.ignore_cert_name);
        assert!(has_header(&request.headers, "pragma"));
        assert_eq!(
            request.request_url()?.as_str(),
            "https://example.invalid/page"
        );
        let _ = request.agent()?;

        let web = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("useragent".into(), "Local Agent".into()),
            ("proxyserver".into(), "localhost:8080".into()),
            ("$webparseruseragent".into(), "Global Agent/1.0".into()),
            ("$webparserproxyserver".into(), "/none".into()),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert_eq!(request.user_agent, "Local Agent");
        assert_eq!(request.proxy, ProxySetting::Custom("localhost:8080".into()));
        Ok(())
    }

    #[test]
    fn all_documented_webparser_flags_are_parsed() -> Result<()> {
        let web = Web::parse(&Options::from([
            ("url".into(), "http://example.invalid/".into()),
            (
                "flags".into(),
                "Resync | ForceReload | NoCookies | NoCacheWrite | Hyperlink | TempFile | NoAuth | PragmaNoCache | Secure | IgnoreCertName | IgnoreCertDate | IgnoreHTTPRedirect | IgnoreHTTPSRedirect".into(),
            ),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert!(request.flags.resync);
        assert!(request.flags.force_reload);
        assert!(request.flags.no_cookies);
        assert!(request.flags.no_cache_write);
        assert!(request.flags.hyperlink);
        assert!(request.flags.temp_file);
        assert!(request.flags.no_auth);
        assert!(request.flags.pragma_no_cache);
        assert!(request.flags.secure);
        assert!(request.flags.ignore_cert_name);
        assert!(request.flags.ignore_cert_date);
        assert!(request.flags.ignore_http_redirect);
        assert!(request.flags.ignore_https_redirect);

        let web = Web::parse(&Options::from([
            ("url".into(), "http://example.invalid/".into()),
            ("flags".into(), "Resync".into()),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert!(has_header(&request.headers, "cache-control"));
        Ok(())
    }

    #[test]
    fn temp_file_flag_spills_response_through_a_temporary_file() -> Result<()> {
        let bytes = b"<title>TempFile</title>".to_vec();
        assert_eq!(spill_to_temp(bytes.clone())?, bytes);
        Ok(())
    }

    #[test]
    fn proxy_server_routes_http_requests() -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let connect = read_http_head(&mut stream);
            stream
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .unwrap();
            let request = read_http_head(&mut stream);
            let body = "<title>Via Proxy</title>";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            (connect, request)
        });
        let mut web = Web::parse(&Options::from([
            ("url".into(), "http://example.invalid/page".into()),
            (
                "proxyserver".into(),
                format!("127.0.0.1:{}", address.port()),
            ),
            ("useragent".into(), "Proxy-Test/1.0".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        let (connect, received) = server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "Via Proxy");
        assert!(connect.starts_with("CONNECT example.invalid:80 HTTP/1.1"));
        assert!(
            connect
                .to_ascii_lowercase()
                .contains("user-agent: proxy-test/1.0")
        );
        assert!(received.starts_with("GET /page HTTP/1.1"));
        Ok(())
    }

    #[test]
    fn proxy_tunnel_preserves_credentials_and_bypass_rules() -> Result<()> {
        let proxy = build_proxy("http://user:p%40ss@proxy.example:8080", "local.example")?;
        assert!(proxy.force_tunnel());
        assert_eq!(proxy.username(), Some("user"));
        assert_eq!(proxy.password(), Some("p@ss"));
        assert!(proxy.is_no_proxy(&"http://local.example/".parse()?));
        assert!(!proxy.is_no_proxy(&"http://remote.example/".parse()?));
        Ok(())
    }

    #[test]
    fn proxy_modes_and_scheme_specific_registry_values_are_parsed() {
        assert_eq!(ProxySetting::parse(None), ProxySetting::Auto);
        assert_eq!(ProxySetting::parse(Some("/none")), ProxySetting::None);
        assert_eq!(
            ProxySetting::parse(Some("localhost:8080")),
            ProxySetting::Custom("localhost:8080".into())
        );
        assert_eq!(select_proxy("", "http"), None);
        assert_eq!(
            select_proxy("localhost:8080", "http"),
            Some("localhost:8080")
        );
        assert_eq!(
            select_proxy("http=one:80;https=two:443", "https"),
            Some("two:443")
        );
        assert_eq!(
            select_proxy("http=one:80;https=two:443", "http"),
            Some("one:80")
        );
        assert_eq!(select_proxy("http=one:80", "https"), Some("one:80"));
    }

    #[test]
    fn apply_capture_distinguishes_missing_substrings_from_regex_errors() -> Result<()> {
        let mut root = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("regexp".into(), "(one)(two)".into()),
            ("stringindex".into(), "2".into()),
            ("errorstring".into(), "bad".into()),
            ("logsubstringerrors".into(), "0".into()),
        ]))?;
        assert_eq!(
            root.apply_capture(Some(&["whole".into(), "one".into()]), None, false),
            ApplyStatus::MissingSubstring
        );
        assert!(root.value.is_empty());
        assert_eq!(root.apply_capture(None, None, false), ApplyStatus::Error);
        assert_eq!(root.value, "bad");

        let mut child = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("stringindex".into(), "2".into()),
            ("errorstring".into(), "bad".into()),
        ]))?;
        assert_eq!(
            child.apply_capture(Some(&["whole".into(), "one".into()]), None, false),
            ApplyStatus::MissingSubstring
        );
        assert!(child.value.is_empty());
        assert_eq!(
            child.apply_capture(None, None, false),
            ApplyStatus::Unresolved
        );
        assert_eq!(child.value, "bad");

        let mut nested = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("stringindex".into(), "1".into()),
            ("regexp".into(), r"temp:(\d+)".into()),
            ("stringindex2".into(), "2".into()),
            ("errorstring".into(), "bad".into()),
            ("logsubstringerrors".into(), "0".into()),
        ]))?;
        assert_eq!(
            nested.apply_capture(Some(&["whole".into(), "temp:42".into()]), None, false),
            ApplyStatus::MissingSubstring
        );
        assert!(nested.value.is_empty());
        assert_eq!(
            nested.apply_capture(Some(&["whole".into(), "other".into()]), None, true),
            ApplyStatus::Error
        );
        assert_eq!(nested.value, "bad");
        Ok(())
    }

    #[test]
    fn embedded_url_template_substitutes_capture() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            (
                "url".into(),
                "https://example.invalid/icons/[Feed].png".into(),
            ),
            ("stringindex".into(), "1".into()),
        ]))?;
        assert!(web.references("feed"));
        assert_eq!(
            web.apply_capture(Some(&["sun".into(), "sun".into()]), None, true),
            ApplyStatus::Updated
        );
        assert_eq!(web.value, "https://example.invalid/icons/sun.png");
        Ok(())
    }
}
