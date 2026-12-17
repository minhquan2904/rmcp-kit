use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// GET http://127.0.0.1:<port MCP_BIND>/healthz bằng std::net::TcpStream (timeout 3s).
/// 200 -> Ok(()), khác -> Err.
pub fn healthcheck() -> anyhow::Result<()> {
    let port = match std::env::var("MCP_BIND") {
        Ok(s) => s
            .parse::<SocketAddr>()
            .map_err(|_| anyhow::anyhow!("MCP_BIND khong hop le: phai la host:port"))?
            .port(),
        Err(_) => 8000,
    };
    healthcheck_at(SocketAddr::from(([127, 0, 0, 1], port)))
}

/// Nội bộ: test gọi trực tiếp để không đụng env.
pub(crate) fn healthcheck_at(addr: SocketAddr) -> anyhow::Result<()> {
    let timeout = Duration::from_secs(3);
    let mut s = TcpStream::connect_timeout(&addr, timeout)?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status = [0u8; 12];
    s.read_exact(&mut status)?;
    if &status[9..12] == b"200" {
        Ok(())
    } else {
        anyhow::bail!("healthz tra {}", String::from_utf8_lossy(&status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_shot_server(response: &'static [u8]) -> SocketAddr {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("bind: {e:?}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| panic!("local_addr: {e:?}"));
        std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut buf = [0u8; 256];
                let _ = conn.read(&mut buf);
                let _ = conn.write_all(response);
            }
        });
        addr
    }

    #[test]
    fn healthcheck_at_non_200_err() {
        let addr =
            one_shot_server(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
        assert!(healthcheck_at(addr).is_err());
    }

    #[test]
    fn healthcheck_at_closed_port_err() {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("bind: {e:?}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| panic!("local_addr: {e:?}"));
        drop(listener);
        assert!(healthcheck_at(addr).is_err());
    }
}
