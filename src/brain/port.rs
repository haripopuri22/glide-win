use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// A loopback port nothing listens on right now, chosen by Windows. The
/// fixed default 8765 clashes with other programs (Docker Desktop, for one).
pub fn free_loopback_port() -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_is_free_to_bind() {
        let port = free_loopback_port().unwrap();
        assert_ne!(port, 0);
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
}
