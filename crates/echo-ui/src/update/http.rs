//! 极简 HTTPS GET（WinHTTP，系统自带，不引入网络库）。只给检查更新用。
//!
//! - 只接受 `https://`；重定向由 WinHTTP 自动跟随（GitHub 下载会跳到 *.githubusercontent.com）；
//! - 走系统代理设置（WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY，Win8.1+）。

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};

use crate::window::wide;

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 句柄由 WinHttp* 返回，只关闭一次
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn check(h: *mut c_void) -> io::Result<Handle> {
    if h.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(h))
    }
}

fn ok(b: i32) -> io::Result<()> {
    if b == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `https://host[:port]/path?query` → (host, port, path)
fn split_url(url: &str) -> io::Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "只支持 https 地址"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (
            h,
            p.parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "端口无效"))?,
        ),
        None => (authority, 443),
    };
    if host.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "地址无效"));
    }
    Ok((host.to_owned(), port, path.to_owned()))
}

fn query_number(req: &Handle, info: u32) -> Option<u64> {
    let mut v: u32 = 0;
    let mut len = size_of::<u32>() as u32;
    // SAFETY: 缓冲区是一个 u32，长度如实传入
    let r = unsafe {
        WinHttpQueryHeaders(
            req.0,
            info | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut v).cast(),
            &mut len,
            null_mut(),
        )
    };
    (r != 0).then_some(u64::from(v))
}

/// GET `url`，把响应体分块交给 `sink`。`progress(已收, 总长)`，总长未知时为 0。
/// 非 2xx 状态码返回错误。
pub fn get(
    url: &str,
    accept: &str,
    sink: &mut dyn FnMut(&[u8]) -> io::Result<()>,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<()> {
    let (host, port, path) = split_url(url)?;
    let agent = wide(&format!("Echo/{} (Windows)", env!("CARGO_PKG_VERSION")));
    // SAFETY: 所有字符串以 0 结尾，在调用期间有效
    unsafe {
        let session = check(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        // 解析 / 连接 / 发送 / 接收：10s / 15s / 30s / 60s
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 30_000, 60_000);
        let host_w = wide(&host);
        let conn = check(WinHttpConnect(session.0, host_w.as_ptr(), port, 0))?;
        let verb = wide("GET");
        let path_w = wide(&path);
        let req = check(WinHttpOpenRequest(
            conn.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let headers = wide(&format!(
            "Accept: {accept}\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
        ));
        ok(WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            u32::MAX, // -1：以 0 结尾
            null(),
            0,
            0,
            0,
        ))?;
        ok(WinHttpReceiveResponse(req.0, null_mut()))?;

        let status = query_number(&req, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        let total = query_number(&req, WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0);
        let mut got: u64 = 0;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut n: u32 = 0;
            ok(WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            sink(&buf[..n as usize])?;
            got += u64::from(n);
            progress(got, total);
        }
        if total != 0 && got != total {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "下载不完整"));
        }
    }
    Ok(())
}

/// GET 文本，最多 `limit` 字节。
pub fn get_text(url: &str, accept: &str, limit: usize) -> io::Result<String> {
    let mut body = Vec::new();
    get(
        url,
        accept,
        &mut |chunk| {
            if body.len() + chunk.len() > limit {
                return Err(io::Error::other("响应过大"));
            }
            body.extend_from_slice(chunk);
            Ok(())
        },
        &mut |_, _| {},
    )?;
    String::from_utf8(body).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::split_url;

    #[test]
    fn split() {
        assert_eq!(
            split_url("https://api.github.com/repos/a/b?x=1").unwrap(),
            ("api.github.com".into(), 443, "/repos/a/b?x=1".into())
        );
        assert_eq!(
            split_url("https://h:8443").unwrap(),
            ("h".into(), 8443, "/".into())
        );
        assert!(split_url("http://h/").is_err());
    }

    /// 真实联网：`cargo test -p echo-ui -- --ignored github_api`
    #[test]
    #[ignore = "需要联网"]
    fn github_api() {
        let json = super::get_text(
            "https://api.github.com/repos/jrsoftware/issrc/releases/latest",
            "application/vnd.github+json",
            1 << 20,
        )
        .unwrap();
        assert!(json.contains("tag_name"));
        // 跟随重定向下载一个小文件
        let mut n = 0usize;
        super::get(
            "https://github.com/jrsoftware/issrc/raw/main/README.md",
            "*/*",
            &mut |c| {
                n += c.len();
                Ok(())
            },
            &mut |_, _| {},
        )
        .unwrap();
        assert!(n > 100);
    }
}
