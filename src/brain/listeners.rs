//! Which process owns the TCP listener on a loopback port, from Windows'
//! own table. A connection that succeeds only says that something listens;
//! this says who.

use std::io;
use std::net::Ipv4Addr;

use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::AF_INET;

const NO_ERROR: u32 = 0;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
/// One MIB_TCPROW_OWNER_PID: state, local address, local port, remote
/// address, remote port, owning process id.
const ROW_FIELDS: usize = 6;

/// The process listening on `port` on 127.0.0.1 (or on every address).
pub fn listener_owner(port: u16) -> io::Result<Option<u32>> {
    Ok(owner_in_table(&tcp_listeners()?, port))
}

/// The table as Windows writes it: the row count, then the rows.
fn tcp_listeners() -> io::Result<Vec<u32>> {
    let mut size: u32 = 0;
    loop {
        let mut table = vec![0u32; (size as usize).div_ceil(4).max(1)];
        // SAFETY: `table` holds at least `size` bytes, and Windows writes no more.
        let result = unsafe {
            GetExtendedTcpTable(
                Some(table.as_mut_ptr().cast()),
                &mut size,
                false,
                u32::from(AF_INET.0),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match result {
            NO_ERROR => return Ok(table),
            ERROR_INSUFFICIENT_BUFFER => continue, // `size` now says how much
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

fn owner_in_table(table: &[u32], port: u16) -> Option<u32> {
    let (&count, rows) = table.split_first()?;
    rows.chunks_exact(ROW_FIELDS)
        .take(count as usize)
        .find(|row| {
            let address = Ipv4Addr::from(row[1].to_ne_bytes());
            let row_port = u16::from_be(row[2] as u16);
            row_port == port && (address.is_loopback() || address.is_unspecified())
        })
        .map(|row| row[5])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn row(address: Ipv4Addr, port: u16, pid: u32) -> [u32; ROW_FIELDS] {
        let listen = 2;
        let address = u32::from_ne_bytes(address.octets());
        [listen, address, u32::from(port.to_be()), 0, 0, pid]
    }

    #[test]
    fn finds_the_owner_of_a_loopback_or_any_address_listener() {
        let mut table = vec![3];
        table.extend(row(Ipv4Addr::new(192, 168, 1, 5), 5000, 11));
        table.extend(row(Ipv4Addr::LOCALHOST, 5000, 22));
        table.extend(row(Ipv4Addr::UNSPECIFIED, 6000, 33));
        assert_eq!(owner_in_table(&table, 5000), Some(22));
        assert_eq!(owner_in_table(&table, 6000), Some(33));
        assert_eq!(owner_in_table(&table, 7000), None);
        assert_eq!(owner_in_table(&[], 5000), None);
    }

    #[test]
    fn this_process_owns_its_own_listener() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(listener_owner(port).unwrap(), Some(std::process::id()));
    }
}
