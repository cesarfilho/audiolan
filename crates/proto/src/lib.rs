//! Protocolo compartilhado entre servidor e cliente.
//!
//! Formato do datagrama UDP:
//! ```text
//! [0]      kind   (1 byte)
//! [1..3]   seq    (u16 big-endian)
//! [3..]    payload (Opus para AUDIO, vazio para BYE/HELLO)
//! ```

/// Porta UDP padrão da sessão de áudio.
pub const PORT: u16 = 47823;

/// Tipo de serviço mDNS anunciado pelo servidor (com ponto final, exigido pelo mdns-sd).
pub const SERVICE_TYPE: &str = "_audiolan._udp.local.";

/// Nome do instance mDNS anunciado pelo servidor.
pub const SERVICE_NAME: &str = "audiolan";

/// Versão do protocolo (enviada no HELLO; desconhecer = recusar).
pub const VERSION: u8 = 1;

pub mod kind {
    pub const AUDIO: u8 = 0x01;
    pub const HELLO: u8 = 0x02;
    pub const BYE: u8 = 0x03;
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
        Self { kind: kind::AUDIO, seq, payload }
    }

    pub fn hello() -> Self {
        Self { kind: kind::HELLO, seq: 0, payload: vec![VERSION] }
    }

    /// Keepalive pós-conexão (HELLO sem payload; nunca recebe resposta, senão vira loop).
    pub fn ping() -> Self {
        Self { kind: kind::HELLO, seq: 0, payload: Vec::new() }
    }

    pub fn bye() -> Self {
        Self { kind: kind::BYE, seq: 0, payload: Vec::new() }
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
        if !matches!(kind, kind::AUDIO | kind::HELLO | kind::BYE) {
            return Err(DecodeError::UnknownKind(kind));
        }
        let seq = u16::from_be_bytes([bytes[1], bytes[2]]);
        Ok(Packet { kind, seq, payload: bytes[HEADER_LEN..].to_vec() })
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
    fn hello_carries_version_and_ping_does_not() {
        let p = Packet::hello();
        let d = Packet::decode(&p.encode()).unwrap();
        assert_eq!(d.kind, kind::HELLO);
        assert_eq!(d.payload, vec![VERSION]);

        let p = Packet::ping();
        let d = Packet::decode(&p.encode()).unwrap();
        assert_eq!(d.kind, kind::HELLO);
        assert!(d.payload.is_empty());
    }

    #[test]
    fn rejects_truncated_and_unknown() {
        assert_eq!(Packet::decode(&[0x01, 0x00]), Err(DecodeError::Truncated));
        assert_eq!(Packet::decode(&[0x77, 0x00, 0x00]), Err(DecodeError::UnknownKind(0x77)));
    }
}
