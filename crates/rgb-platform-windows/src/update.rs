//! Newer versions, from this project's releases on GitHub. Nothing else in the programs uses the
//! network.
//!
//! `cargo xtask package` names the installer, and `assets/windows/setup.iss` handles `/UPDATE`.

use crate::wide;
use rgb_core::Paths;
use serde_json::Value;
use std::ffi::c_void;
use std::fmt;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// For people: the newest release.
pub const PAGE: &str = "https://github.com/Aspenini/ConjureRGB/releases/latest";
/// Drafts and test versions are not in this.
const LATEST: &str = "https://api.github.com/repos/Aspenini/ConjureRGB/releases/latest";
/// An installer is loaded from nowhere else.
const DOWNLOADS: &str = "https://github.com/Aspenini/ConjureRGB/releases/download/";

const MOST_JSON: usize = 1 << 20;
const MOST_INSTALLER: usize = 200 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("cargo checks the version")
    }

    /// Reads `0.1.0` or `v0.1.0`.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|p| p.parse().ok());
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Version(version))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// A newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// What its author wrote about it.
    pub notes: String,
    installer: String,
    sha256: String,
}

impl Release {
    /// One that cannot be loaded, for tests and snapshots of the window.
    pub fn made_up() -> Self {
        Release {
            version: Version([9, 8, 7]),
            notes: "Adds support for the Mystery Keyboard.".into(),
            installer: String::new(),
            sha256: String::new(),
        }
    }
}

/// Whether this copy was put here by the installer, which can then replace it. A portable copy and
/// one that was just built are not.
pub fn can_install() -> bool {
    std::env::current_exe().is_ok_and(|program| {
        program.with_file_name("unins000.exe").is_file()
            && !program.with_file_name(rgb_core::PORTABLE_MARK).exists()
    })
}

/// Asks GitHub for a version newer than this one.
pub fn check() -> Result<Option<Release>, String> {
    // The installer of the last update is of no more use.
    if let Ok(folder) = folder() {
        let _ = std::fs::remove_dir_all(folder);
    }
    match get(LATEST, MOST_JSON, |_| {})? {
        (200, json) => newer(&json, Version::current()),
        // Nothing has been released.
        (404, _) => Ok(None),
        (status, _) => Err(format!("GitHub answered with status {status}")),
    }
}

/// Loads the installer, checks it and starts it. This program has to end then, as the installer
/// replaces it; it opens the new one when it is done.
pub fn install(release: &Release, mut progress: impl FnMut(u8)) -> Result<(), String> {
    let (status, installer) = get(&release.installer, MOST_INSTALLER, &mut progress)?;
    if status != 200 {
        return Err(format!("the download failed with status {status}"));
    }
    if sha256(&installer)? != release.sha256 {
        return Err("the download is damaged; nothing was changed".into());
    }
    let text = |e: std::io::Error| e.to_string();
    let folder = folder()?;
    std::fs::create_dir_all(&folder).map_err(text)?;
    let program = folder.join(installer_name(release.version));
    std::fs::write(&program, &installer).map_err(text)?;
    // It shows its progress and any problem, but asks nothing.
    let arguments = ["/SILENT", "/NORESTART", "/UPDATE=1"];
    Command::new(&program).args(arguments).spawn().map(drop).map_err(text)
}

fn folder() -> Result<PathBuf, String> {
    Ok(Paths::discover()?.data.join("update"))
}

fn installer_name(version: Version) -> String {
    format!("ConjureRGB-{version}-windows-x64-setup.exe")
}

/// Reads GitHub's description of a release.
fn newer(json: &[u8], current: Version) -> Result<Option<Release>, String> {
    let json: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let version = json["tag_name"].as_str().and_then(Version::parse);
    let version = version.ok_or("the newest release has no version number")?;
    if version <= current {
        return Ok(None);
    }
    let name = installer_name(version);
    let files = json["assets"].as_array().map(Vec::as_slice).unwrap_or_default();
    let file = files.iter().find(|f| f["name"] == *name);
    let file = file.ok_or(format!("version {version} has no installer"))?;
    let installer = file["browser_download_url"].as_str().filter(|u| u.starts_with(DOWNLOADS));
    let sha256 = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"));
    let (Some(installer), Some(sha256)) = (installer, sha256) else {
        return Err(format!("the installer of version {version} cannot be checked"));
    };
    Ok(Some(Release {
        version,
        notes: json["body"].as_str().unwrap_or("").replace('\r', "").trim().into(),
        installer: installer.into(),
        sha256: sha256.to_lowercase(),
    }))
}

fn sha256(data: &[u8]) -> Result<String, String> {
    let mut hash = [0u8; 32];
    let length = u32::try_from(data.len()).map_err(|e| e.to_string())?;
    // SAFETY: both buffers are valid for the lengths given, and this hash needs no secret.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            data.as_ptr(),
            length,
            hash.as_mut_ptr(),
            32,
        )
    };
    if status != 0 {
        return Err(format!("the download cannot be checked: {status:#010x}"));
    }
    Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
}

/// A WinHTTP handle.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() { Err(problem()) } else { Ok(Handle(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and not used again.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check_call(result: i32) -> Result<(), String> {
    if result == 0 { Err(problem()) } else { Ok(()) }
}

fn problem() -> String {
    // SAFETY: always sound.
    match unsafe { GetLastError() } {
        ERROR_WINHTTP_NAME_NOT_RESOLVED
        | ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_CONNECTION_ERROR
        | ERROR_WINHTTP_TIMEOUT => "GitHub cannot be reached".into(),
        ERROR_WINHTTP_SECURE_FAILURE => "the connection to GitHub is not secure".into(),
        code => format!("the connection failed with code {code}"),
    }
}

/// Loads an address, following redirects, and tells the percentage that is there. Windows checks
/// the certificate and does not go from `https` to `http`.
fn get(url: &str, most: usize, mut progress: impl FnMut(u8)) -> Result<(u32, Vec<u8>), String> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://").ok_or("not a web address")?),
    };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| "not a web address")?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (agent, host, path) = (wide("ConjureRGB"), wide(host), wide(path));
    let accept = wide("Accept: application/vnd.github+json, application/octet-stream");
    // SAFETY: every text ends with a zero and outlives the calls, the handles are open, and a
    // handle is closed after those made from it.
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(agent.as_ptr(), proxy, null(), null(), 0))?;
        check_call(WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 30_000))?;
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let verb = wide("GET");
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ))?;
        // The length -1 means up to the zero.
        check_call(WinHttpSendRequest(request.0, accept.as_ptr(), u32::MAX, null(), 0, 0, 0))?;
        check_call(WinHttpReceiveResponse(request.0, null_mut()))?;
        let status = number(&request, WINHTTP_QUERY_STATUS_CODE).ok_or_else(problem)?;
        let length = number(&request, WINHTTP_QUERY_CONTENT_LENGTH).map(|l| l as usize);
        let mut data = Vec::new();
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut read = 0;
            let room = part.len() as u32;
            check_call(WinHttpReadData(request.0, part.as_mut_ptr().cast(), room, &mut read))?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&part[..read as usize]);
            if data.len() > most {
                return Err("the answer is too large".into());
            }
            if let Some(length) = length.filter(|l| *l > 0) {
                progress((data.len() * 100 / length).min(100) as u8);
            }
        }
        if length.is_some_and(|l| l != data.len()) {
            return Err("the connection ended too early".into());
        }
        Ok((status, data))
    }
}

/// A header of the answer that is a number.
fn number(request: &Handle, header: u32) -> Option<u32> {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: the request is open, and the value has the size given.
    let found = unsafe {
        WinHttpQueryHeaders(
            request.0,
            header | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut value).cast(),
            &mut size,
            null_mut(),
        )
    };
    (found != 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(version("v0.1.10") > version("0.1.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("v0.2.0").to_string(), "0.2.0");
        for wrong in ["", "v1", "0.1", "0.1.0.0", "0.1.0-beta", "nightly"] {
            assert_eq!(Version::parse(wrong), None, "{wrong}");
        }
    }

    fn release(name: &str, url: &str, digest: &str) -> Vec<u8> {
        let file = serde_json::json!({
            "name": name, "browser_download_url": url, "digest": digest
        });
        let body = "Adds a keyboard.\r\n";
        serde_json::json!({ "tag_name": "v0.2.0", "body": body, "assets": [file] })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn only_a_newer_release_with_a_known_installer_is_offered() {
        let name = "ConjureRGB-0.2.0-windows-x64-setup.exe";
        let url = format!("{DOWNLOADS}v0.2.0/{name}");
        let good = release(name, &url, "sha256:AB12");
        let found = newer(&good, version("0.1.0")).unwrap().unwrap();
        assert_eq!((found.version, found.notes.as_str()), (version("0.2.0"), "Adds a keyboard."));
        assert_eq!((found.installer, found.sha256.as_str()), (url.clone(), "ab12"));
        assert_eq!(newer(&good, version("0.2.0")), Ok(None));
        assert_eq!(newer(&good, version("0.3.0")), Ok(None), "never an older one");

        let old = version("0.1.0");
        assert!(newer(&release("other.exe", &url, "sha256:ab"), old).is_err());
        assert!(newer(&release(name, &url, ""), old).is_err(), "it could not be checked");
        let elsewhere = "https://example.com/ConjureRGB-0.2.0-windows-x64-setup.exe";
        assert!(newer(&release(name, elsewhere, "sha256:ab"), old).is_err());
        assert!(newer(b"<html>", old).is_err());
    }

    #[test]
    fn hashes_are_right() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").unwrap(), expected);
    }

    /// Answers one request with `answer` and returns the address.
    fn serve(answer: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let _ = client.read(&mut [0; 4096]);
            let _ = client.write_all(&answer);
        });
        format!("http://{address}/file")
    }

    #[test]
    fn files_are_loaded_whole_or_not_at_all() {
        let body = vec![7u8; 300_000];
        let answer = |length: usize| {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            [head.as_bytes(), &body].concat()
        };
        let mut last = 0;
        let (status, data) = get(&serve(answer(body.len())), 1 << 20, |p| last = p).unwrap();
        assert_eq!((status, last), (200, 100));
        assert!(data == body);
        assert!(get(&serve(answer(body.len() + 1)), 1 << 20, |_| {}).is_err(), "cut off");
        assert!(get(&serve(answer(body.len())), 1000, |_| {}).is_err(), "too large");

        let damaged = Release { installer: serve(answer(body.len())), ..Release::made_up() };
        assert!(install(&damaged, |_| {}).unwrap_err().contains("damaged"));
        let gone = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
        assert_eq!(get(&serve(gone), 1000, |_| {}), Ok((404, Vec::new())));
    }

    /// Needs the network.
    #[test]
    #[ignore]
    fn github_answers() {
        println!("{:?}", check().unwrap());
        // Any small file of a release: these lead to another server.
        let file = "https://github.com/BurntSushi/ripgrep/releases/download/14.1.1/ripgrep-14.1.1-x86_64-pc-windows-msvc.zip.sha256";
        let (status, data) = get(file, 1000, |_| {}).unwrap();
        assert_eq!(status, 200);
        assert!(String::from_utf8(data).unwrap().contains("ripgrep-14.1.1"));
    }
}
