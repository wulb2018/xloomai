use super::*;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_native_tls::{native_tls, TlsAcceptor, TlsConnector};

pub(crate) trait Channel: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Channel for T {}
pub(crate) type Stream = Box<dyn Channel>;

#[derive(Clone)]
pub enum ServerSecurity {
    Loopback,
    Tls {
        acceptor: TlsAcceptor,
        token: [u8; 32],
    },
}
#[derive(Clone)]
pub enum ClientSecurity {
    Loopback,
    Tls {
        connector: TlsConnector,
        dns_name: String,
        token: [u8; 32],
    },
}
fn local(addr: SocketAddr) -> Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err("RPC without encryption only works on the loopback address of this computer".into())
    }
}
impl ServerSecurity {
    pub fn tls(pkcs12: &[u8], password: &str, token: [u8; 32]) -> Result<Self> {
        let identity = native_tls::Identity::from_pkcs12(pkcs12, password).map_err(err)?;
        let acceptor = native_tls::TlsAcceptor::new(identity).map_err(err)?.into();
        Ok(Self::Tls { acceptor, token })
    }
    pub(crate) async fn accept(&self, s: TcpStream) -> Result<Stream> {
        s.set_nodelay(true).map_err(err)?;
        match self {
            Self::Loopback => {
                local(s.local_addr().map_err(err)?)?;
                local(s.peer_addr().map_err(err)?)?;
                Ok(Box::new(s))
            }
            Self::Tls { acceptor, token } => {
                let mut s = acceptor.accept(s).await.map_err(err)?;
                let mut given = [0; 32];
                s.read_exact(&mut given).await.map_err(err)?;
                if !bool::from(token.ct_eq(&given)) {
                    return Err("RPC authentication failed".into());
                }
                Ok(Box::new(s))
            }
        }
    }
}
impl ClientSecurity {
    pub fn tls(dns_name: String, ca_der: Option<&[u8]>, token: [u8; 32]) -> Result<Self> {
        if dns_name.is_empty() {
            return Err("missing TLS server name".into());
        }
        let mut b = native_tls::TlsConnector::builder();
        if let Some(ca) = ca_der {
            b.add_root_certificate(native_tls::Certificate::from_der(ca).map_err(err)?);
        }
        Ok(Self::Tls {
            connector: b.build().map_err(err)?.into(),
            dns_name,
            token,
        })
    }
    pub(crate) async fn connect(&self, addr: SocketAddr) -> Result<Stream> {
        if matches!(self, Self::Loopback) {
            local(addr)?;
        }
        let s = TcpStream::connect(addr).await.map_err(err)?;
        s.set_nodelay(true).map_err(err)?;
        match self {
            Self::Loopback => {
                local(s.local_addr().map_err(err)?)?;
                Ok(Box::new(s))
            }
            Self::Tls {
                connector,
                dns_name,
                token,
            } => {
                let mut s = connector.connect(dns_name, s).await.map_err(err)?;
                s.write_all(token).await.map_err(err)?;
                s.flush().await.map_err(err)?;
                Ok(Box::new(s))
            }
        }
    }
}
