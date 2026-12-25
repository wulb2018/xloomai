//! 156: standalone bounded probes. Only numeric loopback SocketAddr values reach std::net.
use std::io::{self, ErrorKind, Read, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs,
    UdpSocket,
};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_millis(150);

// Protocol: section headers, then unique keys with ASCII literals, byte arrays or errors.
fn emit(key: &str, value: impl std::fmt::Debug) {
    println!("{key}\t{value:?}");
}

fn failure(key: &str, err: &io::Error) {
    let code = err
        .raw_os_error()
        .map_or("null".to_owned(), |n| n.to_string());
    println!("{key}\t{:?}\t{code}", err.kind());
}

fn idle(key: &str, result: io::Result<usize>) {
    let err = result.expect_err("idle peer sent no data");
    failure(key, &err);
}

fn addresses() {
    for literal in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        println!("[{literal}]");
        let ip: IpAddr = literal.parse().unwrap();
        let socket = SocketAddr::new(ip, 0);
        let parsed: SocketAddr = socket.to_string().parse().unwrap();
        assert_eq!(socket, parsed);
        assert_eq!(
            parsed.to_socket_addrs().unwrap().collect::<Vec<_>>(),
            [socket]
        );
        emit("socket", parsed.to_string());
        emit("ipv6", ip.is_ipv6());
        emit("loopback", ip.is_loopback());
        emit("canonical", ip.to_canonical().to_string());
        if let IpAddr::V6(v6) = ip {
            emit("mapped", v6.to_ipv4_mapped().is_some());
        }
    }
}

fn local(addr: SocketAddr, ip: IpAddr) -> SocketAddr {
    assert_eq!(addr.ip(), ip);
    assert_ne!(addr.port(), 0);
    addr
}

fn tcp(bind: SocketAddr) -> io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    emit("bound", true);
    let endpoint = local(listener.local_addr()?, bind.ip());
    listener.set_nonblocking(true)?;
    let mut client = TcpStream::connect_timeout(&endpoint, LIMIT)?;
    let source = local(client.local_addr()?, bind.ip());
    assert_eq!(client.peer_addr()?, endpoint);
    let deadline = Instant::now() + LIMIT;
    let mut server = loop {
        match listener.accept() {
            Ok((socket, peer)) => {
                assert_eq!(peer, source);
                break socket;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(e),
        }
    };
    drop(listener);
    emit("connected", true);
    for socket in [&client, &server] {
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(LIMIT))?;
        socket.set_write_timeout(Some(LIMIT))?;
    }
    let mut buf = [0; 16];
    server.set_nonblocking(true)?;
    idle("nonblocking", server.read(&mut buf));
    server.set_nonblocking(false)?;
    server.set_read_timeout(Some(IDLE))?;
    idle("timeout", server.read(&mut buf));
    server.set_read_timeout(Some(LIMIT))?;

    // The next write is withheld until the first payload has been consumed.
    let mut payload = [0; 5];
    client.write_all(&[65, 0, 255])?;
    emit("empty_request", server.read(&mut [])?);
    let n = server.read(&mut buf)?;
    emit("capacity", buf.len());
    emit("first_count", n);
    assert!((1..=3).contains(&n));
    payload[..n].copy_from_slice(&buf[..n]);
    server.read_exact(&mut payload[n..3])?;
    client.write_all(&[128, 90])?;
    client.shutdown(Shutdown::Write)?;
    server.read_exact(&mut payload[3..])?;
    emit("received", payload);
    emit("server_eof", server.read(&mut buf)?);

    server.write_all(&[0, 254])?;
    server.shutdown(Shutdown::Write)?;
    let mut reply = [0; 2];
    client.read_exact(&mut reply)?;
    emit("reverse", reply);
    emit("client_eof", client.read(&mut buf)?);
    Ok(())
}

fn send(socket: &UdpSocket, data: &[u8]) -> io::Result<()> {
    assert_eq!(socket.send(data)?, data.len());
    Ok(())
}

fn receive(socket: &UdpSocket, key: &str) -> io::Result<()> {
    let mut buf = [0; 16];
    let n = socket.recv(&mut buf)?;
    emit(key, &buf[..n]);
    Ok(())
}

fn udp(bind: SocketAddr) -> io::Result<()> {
    let tx = UdpSocket::bind(bind)?;
    emit("bound", true);
    let rx = UdpSocket::bind(bind)?;
    tx.connect(local(rx.local_addr()?, bind.ip()))?;
    rx.connect(local(tx.local_addr()?, bind.ip()))?;
    emit("connected", true);
    tx.set_write_timeout(Some(LIMIT))?;
    let mut buf = [0; 3];
    rx.set_nonblocking(true)?;
    idle("nonblocking", rx.recv(&mut buf));
    rx.set_nonblocking(false)?;
    rx.set_read_timeout(Some(IDLE))?;
    idle("timeout", rx.recv(&mut buf));
    rx.set_read_timeout(Some(LIMIT))?;

    send(&tx, &[1, 0, 255])?;
    send(&tx, &[2])?;
    receive(&rx, "first")?;
    receive(&rx, "second")?;
    send(&tx, &[])?;
    receive(&rx, "empty_datagram")?;
    send(&tx, &[3])?;
    receive(&rx, "after_empty")?;
    let large = [4, 0, 254, 5, 6, 7, 8, 9];
    send(&tx, &large)?;
    emit("sent_large", large);
    emit("capacity", buf.len());
    match rx.recv(&mut buf) {
        Ok(n) => emit("undersized", &buf[..n]),
        Err(e) => failure("undersized", &e),
    }
    send(&tx, &[10])?;
    receive(&rx, "after_large")?;
    Ok(())
}

fn main() {
    addresses();
    for ip in [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ] {
        let bind = SocketAddr::new(ip, 0);
        for (name, probe) in [
            ("tcp", tcp as fn(SocketAddr) -> io::Result<()>),
            ("udp", udp),
        ] {
            println!("[{name}/{ip}]");
            match probe(bind) {
                Ok(()) => emit("complete", true),
                Err(e) => failure("stopped", &e),
            }
        }
    }
}
