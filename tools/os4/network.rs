//! Use only numeric loopback and a private peer on a different source port.
mod support;
use serde_json::json;
use std::{
    env,
    net::{IpAddr, SocketAddr, UdpSocket},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::{Network, NetworkPort, Runtime};

fn main() {
    let mut args = env::args().skip(1);
    let ip: IpAddr = args.next().unwrap().parse().unwrap();
    assert!(ip.is_loopback());
    let tls = SocketAddr::new(ip, args.next().unwrap().parse().unwrap());
    let local = SocketAddr::new(ip, 0);
    let peer = UdpSocket::bind(local).unwrap();
    peer.set_read_timeout(Some(WAIT)).unwrap();
    let target = peer.local_addr().unwrap();
    let mut rt = Runtime::new().unwrap();
    rt.allow_net(if ip.is_ipv4() { "127.0.0.1" } else { "[::1]" })
        .unwrap();
    let owner = "network.Probe";
    rt.allow_net("mcp.test").unwrap();
    rt.allow_endpoint(
        owner,
        "packets",
        NetworkPort::Udp,
        Network {
            targets: vec![target],
            sources: vec![target],
            bindings: vec![local],
            ephemeral: true,
            ..Default::default()
        },
        WAIT,
    )
    .unwrap();
    rt.allow_endpoint(
        owner,
        "stream",
        NetworkPort::Tcp,
        Network {
            targets: vec![tls],
            names: vec![("mcp.test".into(), ip)],
            roots: vec![
                native_tls::Certificate::from_pem(&std::fs::read("cert.pem").unwrap()).unwrap(),
            ],
            require_tls: true,
            ..Default::default()
        },
        WAIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("network.Probe.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();
    let request = |port: u16| json!({"family":if ip.is_ipv4(){"v4"}else{"v6"},"target":{"host":ip.to_string(),"port":port}});
    let responder = thread::spawn(move || {
        let mut buf = [0; 16];
        let (n, addr) = peer.recv_from(&mut buf).unwrap();
        assert_eq!(addr.ip(), ip);
        assert_eq!(&buf[..n], b"go");
        peer.send_to(b"abcdef", addr).unwrap();
        assert_eq!(peer.recv_from(&mut buf).unwrap(), (4, addr));
        assert_eq!(&buf[..4], b"peer");
        let other = UdpSocket::bind(local).unwrap();
        assert_ne!(other.local_addr().unwrap(), target);
        other.send_to(b"ignored", addr).unwrap();
        assert_eq!(peer.recv_from(&mut buf).unwrap(), (4, addr));
        assert_eq!(&buf[..4], b"zero");
        peer.send_to(b"", addr).unwrap();
    });
    let tick = Instant::now();
    let exchange = invoke(&tools, "exchange", request(target.port()));
    assert_eq!(exchange, json!({"ok":true}));
    assert!(tick.elapsed() >= Duration::from_millis(24));
    responder.join().unwrap();
    let certificate = invoke(&tools, "certificate", request(tls.port()));
    assert_eq!(
        certificate["err"]["operation"], "net.tcp.open",
        "{certificate}"
    );
    let mut correct = request(tls.port());
    correct["target"]["host"] = json!("mcp.test");
    assert_eq!(invoke(&tools, "certificate", correct), json!({"ok":true}));
    rt.revoke_net();
    assert!(rt.wait_net_revoked(WAIT));
    assert_eq!(rt.resource_snapshot().readers, Default::default());
    println!(
        "{}",
        json!({"ip":ip,"exchange":exchange,"certificate":certificate})
    );
}
