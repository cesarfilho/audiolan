//! Protocolo compartilhado entre servidor e cliente.
//!
//! Formato do datagrama UDP:
//! ```text
//! [0]      kind   (1 byte)
//! [1..3]   seq    (u16 big-endian)
//! [3..]    payload (Opus para AUDIO, versão no HELLO, nonce no PING/PONG)
//! ```

/// Porta UDP padrão da sessão de áudio.
pub const PORT: u16 = 47823;

/// Tipo de serviço mDNS anunciado pelo servidor (com ponto final, exigido pelo mdns-sd).
pub const SERVICE_TYPE: &str = "_audiolan._udp.local.";

/// Prefixo das instâncias mDNS e nome genérico dos anúncios antigos.
pub const SERVICE_NAME: &str = "audiolan";

/// Versão do protocolo (enviada no HELLO; desconhecer = recusar).
pub const VERSION: u8 = 2;

pub mod kind {
    pub const AUDIO: u8 = 0x01;
    pub const HELLO: u8 = 0x02;
    pub const BYE: u8 = 0x03;
    pub const PING: u8 = 0x04;
    pub const PONG: u8 = 0x05;
}

pub const HEADER_LEN: usize = 3;

#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    pub kind: u8,
    pub seq: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    UnknownKind(u8),
}

impl Packet {
    pub fn audio(seq: u16, payload: Vec<u8>) -> Self {
        Self {
            kind: kind::AUDIO,
            seq,
            payload,
        }
    }

    pub fn hello() -> Self {
        Self {
            kind: kind::HELLO,
            seq: 0,
            payload: vec![VERSION],
        }
    }

    /// Keepalive pós-conexão com nonce para medir RTT através do PONG.
    pub fn ping(nonce: u32) -> Self {
        Self {
            kind: kind::PING,
            seq: 0,
            payload: nonce.to_be_bytes().to_vec(),
        }
    }

    pub fn pong(nonce: u32) -> Self {
        Self {
            kind: kind::PONG,
            seq: 0,
            payload: nonce.to_be_bytes().to_vec(),
        }
    }

    pub fn nonce(&self) -> Option<u32> {
        if !matches!(self.kind, kind::PING | kind::PONG) || self.payload.len() != 4 {
            return None;
        }
        Some(u32::from_be_bytes(self.payload.as_slice().try_into().ok()?))
    }

    pub fn bye() -> Self {
        Self {
            kind: kind::BYE,
            seq: 0,
            payload: Vec::new(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.push(self.kind);
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Packet, DecodeError> {
        if bytes.len() < HEADER_LEN {
            return Err(DecodeError::Truncated);
        }
        let kind = bytes[0];
        if !matches!(
            kind,
            kind::AUDIO | kind::HELLO | kind::BYE | kind::PING | kind::PONG
        ) {
            return Err(DecodeError::UnknownKind(kind));
        }
        let seq = u16::from_be_bytes([bytes[1], bytes[2]]);
        Ok(Packet {
            kind,
            seq,
            payload: bytes[HEADER_LEN..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_roundtrip() {
        let p = Packet::audio(42, vec![1, 2, 3, 4]);
        assert_eq!(Packet::decode(&p.encode()).unwrap(), p);
    }

    #[test]
    fn hello_carries_protocol_version() {
        let p = Packet::hello();
        let d = Packet::decode(&p.encode()).unwrap();
        assert_eq!(d.kind, kind::HELLO);
        assert_eq!(d.payload, vec![VERSION]);
    }

    #[test]
    fn ping_and_pong_roundtrip_the_nonce() {
        let ping = Packet::ping(0x1234_5678);
        let decoded_ping = Packet::decode(&ping.encode()).unwrap();
        assert_eq!(decoded_ping.kind, kind::PING);
        assert_eq!(decoded_ping.nonce(), Some(0x1234_5678));

        let pong = Packet::pong(0x1234_5678);
        let decoded_pong = Packet::decode(&pong.encode()).unwrap();
        assert_eq!(decoded_pong.kind, kind::PONG);
        assert_eq!(decoded_pong.nonce(), Some(0x1234_5678));
    }

    #[test]
    fn rejects_truncated_and_unknown() {
        assert_eq!(Packet::decode(&[0x01, 0x00]), Err(DecodeError::Truncated));
        assert_eq!(
            Packet::decode(&[0x77, 0x00, 0x00]),
            Err(DecodeError::UnknownKind(0x77))
        );
    }
}
