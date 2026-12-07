// Impact test: Added import

use std::collections::HashMap;

pub fn api_function() -> String {
    "API v1".to_string()
}

pub fn use_hashmap() -> HashMap<String, i32> {
    let mut map = HashMap::new();
    map.insert("key".to_string(), 42);
    map
}