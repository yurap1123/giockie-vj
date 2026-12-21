// giockie-test で追加：ネットワークの口（インターフェース）まわりの小物
//
// 元の実装は「最初に見つかった IPv4」だけを使っていたため、口が複数ある PC
// （Wi-Fi ＋ 仮想アダプター ＋ 169.254.x.x など）で相手に届かないアドレスを知らせてしまっていた。
// 公式の Link と同じく、口ごとに合図を送り、その口のアドレスを測定先として知らせる。

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

// 使える IPv4 の口（ループバック以外）
pub fn local_ipv4s() -> Vec<Ipv4Addr> {
    let mut ips: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        })
        .collect();
    ips.sort();
    ips.dedup();
    ips
}

// to へ送るとき OS が使う自分のアドレス（実際には何も送らない）
pub fn local_ip_for(to: Ipv4Addr) -> Option<Ipv4Addr> {
    let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect(SocketAddrV4::new(to, 9)).ok()?;
    match s.local_addr().ok()? {
        std::net::SocketAddr::V4(a) if !a.ip().is_unspecified() => Some(*a.ip()),
        _ => None,
    }
}
