//! The few things each system does its own way: its network cards, its table of neighbours
//! (which MAC address answered for which IP), ping, and the time zone.
use crate::ip::{Mac, Range};
use std::net::Ipv4Addr;
use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{interfaces, neighbours, ping, time_offset};

#[cfg(any(unix, test))]
mod unix;
#[cfg(unix)]
pub use unix::{interfaces, neighbours, ping, time_offset};

/// One network this computer is on.
#[derive(Clone, PartialEq, Debug)]
pub struct Interface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub mac: Option<Mac>,
    /// What a scan would cover.
    pub range: Range,
    /// On a network wider than `range` this can lie outside it. It is asked all the same.
    pub router: Option<Ipv4Addr>,
    pub dns: Vec<Ipv4Addr>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    /// Answered within the last half minute or so.
    Here,
    /// It answered some time ago; the system is asking again.
    Asking,
    /// Asked, and no answer.
    Gone,
}

pub struct Neighbour {
    pub ip: Ipv4Addr,
    pub mac: Mac,
    pub state: State,
}

/// The one with a router comes first: that is the home network, not a virtual one.
fn sort(list: &mut [Interface]) {
    list.sort_by_key(|i| i.router.is_none());
}

pub fn own_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(unix)]
    let name = unix::own_name();
    crate::ip::clean(name.split('.').next().unwrap_or(""), 63)
}

/// Where programs keep their files on this system.
pub fn data_dir() -> Option<PathBuf> {
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) {
        absolute("APPDATA")?
    } else if cfg!(target_os = "macos") {
        absolute("HOME")?.join("Library/Application Support")
    } else {
        absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))?
    };
    Some(base.join("new-on-lan"))
}
