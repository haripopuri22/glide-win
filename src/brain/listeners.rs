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

/// Every process listening on `port` on 127.0.0.1 or on every address.
/// There can be more than one: a program on 0.0.0.0 and the brain on
/// 127.0.0.1 may share a port.
pub fn listener_owners(port: u16) -> io::Result<Vec<u32>> {
    Ok(owners_in_table(&tcp_listeners()?, port))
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

fn owners_in_table(table: &[u32], port: u16) -> Vec<u32> {
    let Some((&count, rows)) = table.split_first() else {
        return Vec::new();
    };
    rows.chunks_exact(ROW_FIELDS)
        .take(count as usize)
        .filter(|row| {
            let address = Ipv4Addr::from(row[1].to_ne_bytes());
            let row_port = u16::from_be(row[2] as u16);
            row_port == port && (address.is_loopback() || address.is_unspecified())
        })
        .map(|row| row[5])
        .collect()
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
    fn finds_the_owners_of_loopback_and_any_address_listeners() {
        let mut table = vec![3];
        table.extend(row(Ipv4Addr::new(192, 168, 1, 5), 5000, 11));
        table.extend(row(Ipv4Addr::LOCALHOST, 5000, 22));
        table.extend(row(Ipv4Addr::UNSPECIFIED, 6000, 33));
        assert_eq!(owners_in_table(&table, 5000), vec![22]);
        assert_eq!(owners_in_table(&table, 6000), vec![33]);
        assert!(owners_in_table(&table, 7000).is_empty());
        assert!(owners_in_table(&[], 5000).is_empty());
    }

    #[test]
    fn a_port_shared_by_any_address_and_loopback_has_both_owners() {
        let mut table = vec![2];
        table.extend(row(Ipv4Addr::UNSPECIFIED, 5000, 11));
        table.extend(row(Ipv4Addr::LOCALHOST, 5000, 22));
        assert_eq!(owners_in_table(&table, 5000), vec![11, 22]);
    }

    #[test]
    fn this_process_owns_its_own_listener() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(listener_owners(port).unwrap(), vec![std::process::id()]);
    }
}
