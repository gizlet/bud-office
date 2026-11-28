//! The handheld's own address on the network, for the pairing page and the
//! hook scripts: its IPv4 address and its mDNS name (`gizlet-a1b2.local`).

use crate::scripts::{valid_host, Address};
use std::net::{IpAddr, UdpSocket};

pub const PORT: u16 = 8787;

/// The address of the interface that would carry traffic off the device.
/// Connecting a UDP socket only picks a route; nothing is sent.
pub fn local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

pub fn hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    let result = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if result != 0 {
        return None;
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    let name = std::str::from_utf8(&buf[..end]).ok()?.trim().to_ascii_lowercase();
    if name.is_empty() || name == "localhost" {
        return None;
    }
    Some(if name.ends_with(".local") || name.contains('.') { name } else { format!("{name}.local") })
}

/// The hosts computers should try, IP first.
pub fn address(port: u16) -> Address {
    let mut hosts = Vec::new();
    if let Some(ip) = local_ip() {
        hosts.push(ip.to_string());
    }
    if let Some(name) = hostname() {
        hosts.push(name);
    }
    hosts.retain(|h| valid_host(h));
    Address { hosts, port }
}
