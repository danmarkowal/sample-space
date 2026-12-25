//! Stores the upper half of each number, which is precise to 0.4%, in half the space.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub fn serialize<S: Serializer>(values: &[f32], serializer: S) -> Result<S::Ok, S::Error> {
    let bytes: Vec<u8> = values.iter().flat_map(|v| (((v.to_bits() as u64 + 0x7fff) >> 16) as u16).to_le_bytes()).collect();
    bytes.serialize(serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<f32>, D::Error> {
    let bytes = Vec::<u8>::deserialize(deserializer)?;
    let (pairs, _) = bytes.as_chunks::<2>();
    Ok(pairs.iter().map(|pair| f32::from_bits((u16::from_le_bytes(*pair) as u32) << 16)).collect())
}
