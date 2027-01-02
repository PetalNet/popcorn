use crate::{
    AuthenticatedSession, NetError, NetResult, POPCORN_LAN_WEIGHTS_ALPN, PeerAuthContext, auth,
};
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    endpoint::{Connection, PortmapperConfig, QuicTransportConfig, presets},
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use std::{net::IpAddr, sync::Arc};

pub fn pqc_crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
}
pub struct PqcEndpointConfig {
    pub secret_key: SecretKey,
    pub relay_mode: RelayMode,
    pub enable_mdns_lan: bool,
    pub alpns: Vec<Vec<u8>>,
}
pub async fn bind_pqc_endpoint(cfg: PqcEndpointConfig) -> NetResult<Endpoint> {
    let transport = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(1u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .datagram_receive_buffer_size(None)
        .build();
    let builder = if matches!(cfg.relay_mode, RelayMode::Disabled) {
        Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled)
    } else {
        Endpoint::builder(presets::N0)
    }
    .crypto_provider(pqc_crypto_provider())
    .secret_key(cfg.secret_key)
    .alpns(cfg.alpns)
    .transport_config(transport)
    .max_tls_tickets(0)
    .keylog(false);
    let endpoint = builder
        .relay_mode(cfg.relay_mode)
        .bind()
        .await
        .map_err(|err| {
            tracing::error!(?err, "failed to bind PQC iroh endpoint");
            NetError::Transport
        })?;
    if cfg.enable_mdns_lan {
        match MdnsAddressLookup::builder().build(endpoint.id()) {
            Ok(mdns) => {
                if let Ok(lookup) = endpoint.address_lookup() {
                    lookup.add(mdns);
                }
            }
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "mDNS LAN discovery unavailable; continuing without mDNS"
                );
            }
        }
    }
    Ok(endpoint)
}

pub fn verify_pqc_handshake(conn: &Connection, expected_alpn: &[u8]) -> NetResult<()> {
    let data = conn
        .handshake_data()
        .and_then(|data| data.downcast::<noq::crypto::rustls::HandshakeData>().ok())
        .ok_or(NetError::Handshake)?;
    if data.negotiated_key_exchange_group != Some(rustls::NamedGroup::X25519MLKEM768)
        || data.protocol.as_deref() != Some(expected_alpn)
        || conn.alpn() != expected_alpn
    {
        return Err(NetError::Handshake);
    }
    Ok(())
}

/// Only this constructor can mint a LAN session. The underlying endpoint
/// cannot be replaced with a relay-enabled one by callers.
pub struct HouseholdLanEndpoint(Endpoint);
pub async fn bind_household_lan_endpoint(secret_key: SecretKey) -> NetResult<HouseholdLanEndpoint> {
    Ok(HouseholdLanEndpoint(
        bind_pqc_endpoint(PqcEndpointConfig {
            secret_key,
            relay_mode: RelayMode::Disabled,
            enable_mdns_lan: true,
            alpns: vec![POPCORN_LAN_WEIGHTS_ALPN.to_vec()],
        })
        .await?,
    ))
}
pub struct LanSession(pub(crate) AuthenticatedSession);
fn local_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

impl LanSession {
    pub fn revalidate(&self, ctx: &PeerAuthContext) -> NetResult<()> {
        self.0.revalidate(ctx)?;
        self.check_path()
    }

    /// Multipath selection can change after authentication.
    pub(crate) fn check_path(&self) -> NetResult<()> {
        let paths = self.0.conn.paths();
        if paths.iter().any(|path| {
            let iroh::TransportAddr::Ip(remote) = path.remote_addr() else {
                return false;
            };
            // Iroh may migrate a loopback connection to another interface
            // on the same host, including a globally addressed interface.
            let same_host = matches!(
                path.local_addr(),
                iroh::endpoint::LocalTransportAddr::Ip(Some(ip)) if *ip == remote.ip()
            );
            path.is_selected() && (local_ip(remote.ip()) || same_host)
        }) {
            Ok(())
        } else {
            self.0.close();
            Err(NetError::Unauthorized)
        }
    }
}
impl HouseholdLanEndpoint {
    pub fn bound_sockets(&self) -> Vec<std::net::SocketAddr> {
        self.0.bound_sockets()
    }
    pub fn addr(&self) -> EndpointAddr {
        self.0.addr()
    }
    pub async fn connect(
        &self,
        addr: EndpointAddr,
        ctx: &PeerAuthContext,
    ) -> NetResult<LanSession> {
        let local = self.addr();
        let permitted = |addr: &std::net::SocketAddr| {
            local_ip(addr.ip()) || local.ip_addrs().any(|a| a.ip() == addr.ip())
        };
        crate::require(addr.ip_addrs().next().is_none() || addr.ip_addrs().any(permitted))?;
        let direct = EndpointAddr::new(addr.id).with_addrs(
            addr.ip_addrs()
                .copied()
                .filter(permitted)
                .map(iroh::TransportAddr::Ip),
        );
        let conn = self
            .0
            .connect(direct, POPCORN_LAN_WEIGHTS_ALPN)
            .await
            .map_err(|_| NetError::Transport)?;
        self.authenticate(conn, ctx).await
    }
    pub async fn accept(&self, ctx: &PeerAuthContext) -> NetResult<LanSession> {
        let conn = self
            .0
            .accept()
            .await
            .ok_or(NetError::Transport)?
            .await
            .map_err(|_| NetError::Transport)?;
        self.authenticate(conn, ctx).await
    }
    async fn authenticate(&self, conn: Connection, ctx: &PeerAuthContext) -> NetResult<LanSession> {
        crate::require(self.0.id().as_bytes() == &ctx.delegation.body.lan_endpoint_id)?;
        let session = LanSession(auth::authenticate(conn, ctx, POPCORN_LAN_WEIGHTS_ALPN).await?);
        session.check_path()?;
        Ok(session)
    }
    pub async fn close(&self) {
        self.0.close().await
    }
}
