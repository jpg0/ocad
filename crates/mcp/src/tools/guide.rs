use anyhow::Result;
use serde_json::{json, Value};

const GUIDE: &str = include_str!("../../../../docs/modelling-guide.md");

pub fn run() -> Result<Value> {
    Ok(json!({ "guide": GUIDE }))
}

#[cfg(test)]
mod tests {
    use super::run;

    #[test]
    fn guide_is_served_whole() {
        let value = run().unwrap();
        let guide = value["guide"].as_str().unwrap();
        assert!(guide.contains("## What costs time"));
    }
}
