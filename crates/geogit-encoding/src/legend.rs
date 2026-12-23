use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::value::ColumnValue;

#[derive(Debug, Clone, PartialEq)]
pub struct Legend {
    pub primary_key_columns: Vec<Uuid>,
    pub value_columns: Vec<Uuid>,
}

// kart keeps the first 160 bits of the sha256 hash
const HASH_LENGTH: usize = 40;

impl Legend {
    pub fn hash(&self) -> String {
        let mut hash = hex::encode(Sha256::digest(self.to_msgpack()));
        hash.truncate(HASH_LENGTH);
        hash
    }

    pub fn to_msgpack(&self) -> Vec<u8> {
        let strings = |ids: &[Uuid]| -> Vec<String> { ids.iter().map(Uuid::to_string).collect() };
        rmp_serde::to_vec(&(
            strings(&self.primary_key_columns),
            strings(&self.value_columns),
        ))
        .expect("legend serialization should not fail")
    }

    pub fn from_msgpack(data: &[u8]) -> Result<Self, LegendError> {
        let (primary_key_columns, value_columns): (Vec<String>, Vec<String>) =
            rmp_serde::from_slice(data).map_err(|e| LegendError::Decode(e.to_string()))?;
        let parse = |ids: Vec<String>| -> Result<Vec<Uuid>, LegendError> {
            ids.iter()
                .map(|id| Uuid::parse_str(id).map_err(|e| LegendError::Decode(e.to_string())))
                .collect()
        };
        Ok(Self {
            primary_key_columns: parse(primary_key_columns)?,
            value_columns: parse(value_columns)?,
        })
    }

    /// Decode a stored feature's values using this legend and the current schema.
    ///
    /// Returns a map of column_name -> value for the current schema.
    /// - Columns in the legend but not in the current schema are dropped.
    /// - Columns in the current schema but not in the legend get NULL.
    pub fn decode_values(
        &self,
        values: &[ColumnValue],
        current_schema: &crate::schema::Schema,
    ) -> std::collections::HashMap<String, ColumnValue> {
        use std::collections::HashMap;

        // Build id -> value map from legend + stored values
        let id_values: HashMap<&Uuid, &ColumnValue> =
            self.value_columns.iter().zip(values.iter()).collect();

        // Map to current schema
        let mut row = HashMap::new();
        for col in &current_schema.0 {
            let val = id_values
                .get(&col.id)
                .map(|v| (*v).clone())
                .unwrap_or(ColumnValue::Null);
            row.insert(col.name.clone(), val);
        }
        row
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LegendError {
    #[error("failed to decode legend: {0}")]
    Decode(String),
}

// Hex encoding helper (avoid pulling in another crate)
mod hex {
    pub fn encode(bytes: impl AsRef<[u8]>) -> String {
        bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legend_roundtrip() {
        let legend = Legend {
            primary_key_columns: vec![Uuid::new_v4()],
            value_columns: vec![Uuid::new_v4(), Uuid::new_v4()],
        };
        let decoded = Legend::from_msgpack(&legend.to_msgpack()).unwrap();
        assert_eq!(decoded, legend);
    }
}
