// Real Rust crate fixture - subset of serde-like functionality

pub mod ser {
    use std::fmt;

    pub trait Serialize {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer;
    }

    pub trait Serializer {
        type Ok;
        type Error;

        fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error>;
        fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error>;
        fn serialize_none(self) -> Result<Self::Ok, Self::Error>;
        fn serialize_some<T: ?Sized>(self, value: &T) -> Result<Self::Ok, Self::Error>
        where
            T: Serialize;
    }
}

pub mod de {
    use std::fmt;

    pub trait Deserialize<'de>: Sized {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>;
    }

    pub trait Deserializer<'de> {
        type Error;

        fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>;
    }

    pub trait Visitor<'de> {
        type Value;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result;
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
        where
            E: std::error::Error;
    }
}

pub mod json {
    use crate::ser::Serialize;

    pub fn to_string<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
        serde_json::to_string(value)
    }

    pub fn to_vec<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_json_serialization() {
        let value = serde_json::json!({"hello": "world"});
        let serialized = json::to_string(&value).unwrap();
        assert!(serialized.contains("hello"));
    }
}