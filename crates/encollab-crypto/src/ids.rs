use std::fmt;
use std::str::FromStr;

use bech32::{Bech32m, Hrp};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{CryptoError, Result};

/// A 32-byte cryptographic hash (BLAKE3).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Hash32(pub [u8; 32]);

impl Hash32 {
    pub const ZERO: Self = Self([0u8; 32]);

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Result<Self> {
        let raw = hex::decode(s).map_err(|e| CryptoError::InvalidId(e.to_string()))?;
        let arr: [u8; 32] = raw
            .try_into()
            .map_err(|_| CryptoError::InvalidId("expected 32-byte hex hash".into()))?;
        Ok(Self(arr))
    }

    pub fn hash_domain(domain: &str, data: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(domain.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(data);
        Self(*hasher.finalize().as_bytes())
    }
}

impl fmt::Debug for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash32({})", &self.to_hex()[..16])
    }
}

impl fmt::Display for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Hash32 {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&self.to_hex())
        } else {
            serde_bytes::serialize(&self.0[..], serializer)
        }
    }
}

impl<'de> Deserialize<'de> for Hash32 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Hash32Visitor;
        impl<'de> serde::de::Visitor<'de> for Hash32Visitor {
            type Value = Hash32;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a 32-byte array or 64-char hex string")
            }

            fn visit_str<E: serde::de::Error>(
                self,
                v: &str,
            ) -> std::result::Result<Self::Value, E> {
                Hash32::from_hex(v).map_err(E::custom)
            }

            fn visit_bytes<E: serde::de::Error>(
                self,
                v: &[u8],
            ) -> std::result::Result<Self::Value, E> {
                let arr: [u8; 32] = v
                    .try_into()
                    .map_err(|_| E::custom("expected 32 bytes for Hash32"))?;
                Ok(Hash32(arr))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut arr = [0u8; 32];
                for (i, slot) in arr.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| serde::de::Error::invalid_length(i, &self))?;
                }
                Ok(Hash32(arr))
            }
        }
        if deserializer.is_human_readable() {
            deserializer.deserialize_any(Hash32Visitor)
        } else {
            deserializer.deserialize_bytes(Hash32Visitor)
        }
    }
}

macro_rules! define_bech32_id {
    ($name:ident, $hrp:literal, $domain:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);

        impl $name {
            pub const HRP: &'static str = $hrp;

            pub fn from_bytes(bytes: [u8; 32]) -> Self {
                Self(bytes)
            }

            pub fn as_bytes(&self) -> &[u8; 32] {
                &self.0
            }

            /// Derive this identifier deterministically from canonical Link-1 or key bytes.
            pub fn derive_from_bytes(material: &[u8]) -> Self {
                Self(Hash32::hash_domain($domain, material).0)
            }

            pub fn encode(&self) -> String {
                let hrp = Hrp::parse_unchecked(Self::HRP);
                bech32::encode::<Bech32m>(hrp, &self.0).expect("valid fixed hrp")
            }

            pub fn decode(s: &str) -> Result<Self> {
                let (hrp, data) =
                    bech32::decode(s).map_err(|e| CryptoError::InvalidId(e.to_string()))?;
                if hrp.as_str() != Self::HRP {
                    return Err(CryptoError::InvalidId(format!(
                        "expected HRP '{}', got '{}'",
                        Self::HRP,
                        hrp
                    )));
                }
                let arr: [u8; 32] = data
                    .try_into()
                    .map_err(|_| CryptoError::InvalidId("expected 32-byte payload".into()))?;
                Ok(Self(arr))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.encode())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let s = self.encode();
                write!(f, "{}({}..)", stringify!($name), &s[..14])
            }
        }

        impl FromStr for $name {
            type Err = CryptoError;
            fn from_str(s: &str) -> Result<Self> {
                Self::decode(s)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(
                &self,
                serializer: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                if serializer.is_human_readable() {
                    serializer.serialize_str(&self.encode())
                } else {
                    serde_bytes::serialize(&self.0[..], serializer)
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                struct IdVisitor;
                impl<'de> serde::de::Visitor<'de> for IdVisitor {
                    type Value = $name;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        write!(f, "a 32-byte array or bech32m {} string", stringify!($name))
                    }

                    fn visit_str<E: serde::de::Error>(
                        self,
                        v: &str,
                    ) -> std::result::Result<Self::Value, E> {
                        $name::decode(v).map_err(E::custom)
                    }

                    fn visit_bytes<E: serde::de::Error>(
                        self,
                        v: &[u8],
                    ) -> std::result::Result<Self::Value, E> {
                        let arr: [u8; 32] =
                            v.try_into().map_err(|_| E::custom("expected 32 bytes"))?;
                        Ok($name(arr))
                    }

                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> std::result::Result<Self::Value, A::Error> {
                        let mut arr = [0u8; 32];
                        for (i, slot) in arr.iter_mut().enumerate() {
                            *slot = seq
                                .next_element()?
                                .ok_or_else(|| serde::de::Error::invalid_length(i, &self))?;
                        }
                        Ok($name(arr))
                    }
                }
                if deserializer.is_human_readable() {
                    deserializer.deserialize_any(IdVisitor)
                } else {
                    deserializer.deserialize_bytes(IdVisitor)
                }
            }
        }
    };
}

define_bech32_id!(UserId, "u", "encollab-v1-user-id");
define_bech32_id!(TeamId, "t", "encollab-v1-team-id");
define_bech32_id!(DeviceId, "d", "encollab-v1-device-id");
