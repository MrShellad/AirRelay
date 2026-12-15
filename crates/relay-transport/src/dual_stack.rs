//! Cross-platform IPv4 + IPv6 dual-stack socket helpers (`IPV6_V6ONLY = false`).
//!
//! Binds `[::]:port` in dual-stack mode so a single port accepts both IPv4 (`::ffff:x.x.x.x`)
//! and native IPv6 peers, gracefully falling back to IPv4 `0.0.0.0:port` on hosts with IPv6 disabled.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, TcpListener, UdpSocket},
};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};

/// Binds a dual-stack IPv4+IPv6 TCP listener on `[::]:port` (`IPV6_V6ONLY = false`),
/// falling back to `0.0.0.0:port` only when IPv6 is unsupported/disabled on the host
/// (never when `port` is already in use by another dual-stack listener).
pub fn bind_dual_stack_tcp(port: u16) -> io::Result<TcpListener> {
    match try_bind_dual_stack_tcp_v6(port) {
        Ok(listener) => Ok(listener),
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => Err(err),
        Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)),
    }
}

fn try_bind_dual_stack_tcp_v6(port: u16) -> io::Result<TcpListener> {
    // On Windows, binding `[::]:port` can succeed even when another process already holds
    // `0.0.0.0:port` (stealing IPv4 traffic). Probe IPv4 availability first when `port != 0`.
    #[cfg(windows)]
    if port != 0 {
        let probe = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        drop(probe);
    }
    let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_only_v6(false)?;
    #[cfg(not(windows))]
    let _ = socket.set_reuse_address(true);
    let addr = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0));
    socket.bind(&SockAddr::from(addr))?;
    socket.listen(128)?;
    Ok(socket.into())
}

/// Binds a dual-stack IPv4+IPv6 UDP socket on `[::]:port` (`IPV6_V6ONLY = false`),
/// falling back to `0.0.0.0:port` only when IPv6 is unsupported/disabled on the host.
pub fn bind_dual_stack_udp(port: u16, recv_buf_bytes: Option<usize>) -> io::Result<UdpSocket> {
    match try_bind_dual_stack_udp_v6(port, recv_buf_bytes) {
        Ok(sock) => Ok(sock),
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => Err(err),
        Err(_) => {
            let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            if let Some(sz) = recv_buf_bytes {
                let _ = socket.set_recv_buffer_size(sz);
            }
            let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
            socket.bind(&SockAddr::from(addr))?;
            Ok(socket.into())
        }
    }
}

fn try_bind_dual_stack_udp_v6(port: u16, recv_buf_bytes: Option<usize>) -> io::Result<UdpSocket> {
    #[cfg(windows)]
    if port != 0 {
        let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
        drop(probe);
    }
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(false)?;
    if let Some(sz) = recv_buf_bytes {
        let _ = socket.set_recv_buffer_size(sz);
    }
    let addr = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0));
    socket.bind(&SockAddr::from(addr))?;
    Ok(socket.into())
}

/// Normalizes IPv4-mapped IPv6 addresses (`::ffff:192.168.1.10`) back to native `IpAddr::V4`
/// so peer allowlists, pairing records, and UI displays stay consistent.
#[inline]
pub fn normalize_peer_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        other => other,
    }
}

/// Adapts a remote `SocketAddr` for sending/connecting from a local dual-stack socket:
/// when the local socket is IPv6 dual-stack and the target is IPv4, converts to `::ffff:a.b.c.d`.
#[inline]
pub fn adapt_target_for_socket(local_is_v6: bool, target: SocketAddr) -> SocketAddr {
    if local_is_v6 {
        match target {
            SocketAddr::V4(v4) => {
                SocketAddr::V6(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0))
            }
            SocketAddr::V6(v6) => SocketAddr::V6(v6),
        }
    } else {
        SocketAddr::new(normalize_peer_ip(target.ip()), target.port())
    }
}

/// Returns `true` if an IPv6 address is routable without requiring an OS interface `scope_id`
/// (global unicast or unique-local `fc00::/7`, excluding loopback, unspecified, multicast, and `fe80::/10`).
#[inline]
pub fn is_routable_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    // Exclude link-local (`fe80::/10`) because bare addresses without scope_id fail to connect.
    let first_seg = ip.segments()[0];
    (first_seg & 0xffc0) != 0xfe80
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};

    use super::{
        adapt_target_for_socket, bind_dual_stack_tcp, bind_dual_stack_udp, is_routable_ipv6,
        normalize_peer_ip,
    };

    #[test]
    fn normalizes_ipv4_mapped_and_filters_link_local_ipv6() {
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 168, 1, 20).to_ipv6_mapped());
        assert_eq!(
            normalize_peer_ip(mapped),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))
        );

        let adapted = adapt_target_for_socket(
            true,
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 8899),
        );
        assert!(adapted.is_ipv6());
        assert_eq!(
            normalize_peer_ip(adapted.ip()),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))
        );

        assert!(!is_routable_ipv6("fe80::1234:5678".parse().unwrap()));
        assert!(!is_routable_ipv6(Ipv6Addr::LOCALHOST));
        assert!(is_routable_ipv6("fd12:3456:789a::1".parse().unwrap()));
        assert!(is_routable_ipv6("240e:1234::1".parse().unwrap()));
    }

    #[test]
    fn dual_stack_tcp_and_udp_accept_ipv4_and_ipv6_loopback() {
        let listener = bind_dual_stack_tcp(0).expect("bind dual-stack tcp");
        let port = listener.local_addr().unwrap().port();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
        if listener.local_addr().unwrap().is_ipv6() {
            assert!(TcpStream::connect((Ipv6Addr::LOCALHOST, port)).is_ok());
        }

        let udp = bind_dual_stack_udp(0, None).expect("bind dual-stack udp");
        let uport = udp.local_addr().unwrap().port();
        let client_v4 = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        assert!(
            client_v4
                .send_to(b"ping", (Ipv4Addr::LOCALHOST, uport))
                .is_ok()
        );
        if udp.local_addr().unwrap().is_ipv6() {
            let client_v6 = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
            assert!(
                client_v6
                    .send_to(b"ping6", (Ipv6Addr::LOCALHOST, uport))
                    .is_ok()
            );
        }
    }
}
