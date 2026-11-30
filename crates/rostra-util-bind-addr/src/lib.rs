use std::net::SocketAddr;
#[cfg(unix)]
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An address the local web server can listen on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindAddr {
    Tcp(SocketAddr),
    #[cfg(unix)]
    Unix(PathBuf),
}

impl BindAddr {
    /// Return the address for TCP listeners.
    pub fn tcp_addr(&self) -> Option<SocketAddr> {
        match self {
            Self::Tcp(addr) => Some(*addr),
            #[cfg(unix)]
            Self::Unix(_) => None,
        }
    }
}

impl FromStr for BindAddr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.parse() {
            Ok(addr) => Ok(Self::Tcp(addr)),
            #[cfg(unix)]
            Err(_) => Ok(Self::Unix(PathBuf::from(s))),
            #[cfg(not(unix))]
            Err(_) => {
                Err("expected a TCP socket address, such as 127.0.0.1:3377 or [::1]:3377".into())
            }
        }
    }
}

impl std::fmt::Display for BindAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindAddr::Tcp(addr) => write!(f, "{addr}"),
            #[cfg(unix)]
            BindAddr::Unix(path) => write!(f, "{}", path.display()),
        }
    }
}
