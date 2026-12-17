use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// The tray's brain listens here when it can, so `glide mcp` finds it across
/// brain restarts (a model switch). Freefall's own brain uses 8765 and its
/// MCP server over HTTP 8766.
pub const GLIDE_PORT: u16 = 8771;

/// `preferred` when it is free, else any free loopback port.
pub fn loopback_port_preferring(preferred: u16) -> io::Result<u16> {
    match TcpListener::bind((Ipv4Addr::LOCALHOST, preferred)) {
        Ok(_) => Ok(preferred),
        Err(_) => free_loopback_port(),
    }
}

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
    fn a_taken_preferred_port_gives_way_to_a_free_one() {
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert_ne!(loopback_port_preferring(port).unwrap(), port);
        drop(taken);
        assert_eq!(loopback_port_preferring(port).unwrap(), port);
    }

    #[test]
    fn the_port_is_free_to_bind() {
        let port = free_loopback_port().unwrap();
        assert_ne!(port, 0);
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
}
