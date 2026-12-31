//! Windows: the IP Helper API. None of these calls needs administrator rights.
#![allow(non_upper_case_globals)] // the names of the neighbour states are Windows' own
use super::{Interface, Neighbour, State};
use crate::ip::{Mac, Range};
use std::net::Ipv4Addr;
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// SAFETY: `address` must come from Windows and still be alive.
unsafe fn ipv4(address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    let sockaddr = address.lpSockaddr;
    if sockaddr.is_null() || (*sockaddr).sa_family != AF_INET {
        return None;
    }
    // the bytes are in network order in memory, which is the order Ipv4Addr wants
    Some(Ipv4Addr::from((*sockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_ne_bytes()))
}

fn mac(bytes: &[u8], len: u32) -> Option<Mac> {
    (len == 6).then(|| Mac(bytes[..6].try_into().expect("six bytes")))
}

pub fn interfaces() -> Result<Vec<Interface>, String> {
    let mut size = 16 * 1024u32;
    // u64 so the buffer has the alignment the struct needs
    let mut buffer: Vec<u64>;
    loop {
        buffer = vec![0; size as usize / 8 + 1];
        // SAFETY: the buffer is at least `size` bytes; Windows writes a linked list into it
        let code = unsafe { GetAdaptersAddresses(AF_INET as u32, GAA_FLAG_INCLUDE_GATEWAYS, null(), buffer.as_mut_ptr().cast(), &mut size) };
        match code {
            0 => break,
            ERROR_BUFFER_OVERFLOW => continue, // `size` now holds what it needs
            232 => return Ok(Vec::new()),      // ERROR_NO_DATA: no network cards
            _ => return Err(format!("Windows would not list the network cards (error {code})")),
        }
    }
    let mut list = Vec::new();
    // SAFETY: every pointer below points into `buffer`, which outlives this block, or is null
    unsafe {
        let mut card: *const IP_ADAPTER_ADDRESSES_LH = buffer.as_ptr().cast();
        while let Some(c) = card.as_ref() {
            card = c.Next;
            if c.OperStatus != IfOperStatusUp || c.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let mut name = Vec::new();
            while !c.FriendlyName.is_null() && *c.FriendlyName.add(name.len()) != 0 {
                name.push(*c.FriendlyName.add(name.len()));
            }
            let mut router = None;
            let mut next = c.FirstGatewayAddress;
            while let Some(g) = next.as_ref() {
                router = router.or(ipv4(&g.Address));
                next = g.Next;
            }
            let mut dns = Vec::new();
            let mut next = c.FirstDnsServerAddress;
            while let Some(d) = next.as_ref() {
                dns.extend(ipv4(&d.Address));
                next = d.Next;
            }
            let mut next = c.FirstUnicastAddress;
            while let Some(u) = next.as_ref() {
                next = u.Next;
                let Some(ip) = ipv4(&u.Address) else { continue };
                let Some(range) = Range::around(ip, u.OnLinkPrefixLength) else { continue };
                list.push(Interface {
                    name: String::from_utf16_lossy(&name),
                    ip,
                    mac: mac(&c.PhysicalAddress, c.PhysicalAddressLength),
                    range,
                    router: router.filter(|r| range.contains(*r)),
                    dns: dns.clone(),
                });
            }
        }
    }
    super::sort(&mut list);
    Ok(list)
}

pub fn neighbours() -> Result<Vec<Neighbour>, String> {
    let mut table: *mut MIB_IPNET_TABLE2 = null_mut();
    // SAFETY: Windows allocates the table; it is read within its own count and then freed once
    unsafe {
        let code = GetIpNetTable2(AF_INET, &mut table);
        if code != 0 || table.is_null() {
            return Err(format!("Windows would not show its address table (error {code})"));
        }
        let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast::<MIB_IPNET_ROW2>(), (*table).NumEntries as usize);
        let list = rows
            .iter()
            .filter_map(|row| {
                Some(Neighbour {
                    ip: Ipv4Addr::from(row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()),
                    mac: mac(&row.PhysicalAddress, row.PhysicalAddressLength).filter(|m| m.is_device())?,
                    state: match row.State {
                        NlnsReachable => State::Here,
                        NlnsUnreachable | NlnsIncomplete => State::Gone,
                        _ => State::Asking,
                    },
                })
            })
            .collect();
        FreeMibTable(table.cast());
        Ok(list)
    }
}

/// One ping. Ok(None) means no answer within a second.
pub fn ping(ip: Ipv4Addr) -> Result<Option<f32>, String> {
    let data = *b"new-on-lan";
    // room for one reply, its data, and the 8 bytes an ICMP error adds; u64 for alignment
    let mut reply = [0u64; 16];
    // SAFETY: the handle is checked and closed once; both buffers outlive the call, which waits
    unsafe {
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE {
            return Err("Windows would not open a ping".into());
        }
        let start = Instant::now();
        let count = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(ip.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            null(),
            reply.as_mut_ptr().cast(),
            size_of_val(&reply) as u32,
            1000,
        );
        // Windows' own figure is in whole milliseconds, and home networks are faster than that
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        IcmpCloseHandle(handle);
        let answer = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
        Ok((count > 0 && answer.Status == IP_SUCCESS).then_some(ms))
    }
}

/// Seconds to add to UTC to get local time.
pub fn time_offset() -> i64 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: Windows fills in the struct it is given
    let season = unsafe { GetTimeZoneInformation(&mut zone) };
    let extra = match season {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0, // no summer time here
    };
    -60 * i64::from(zone.Bias + extra)
}
