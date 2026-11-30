use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct FakeLockdown {
    values: BTreeMap<(String, Option<String>), ValueOutcome>,
    writes: Vec<(String, Option<String>, Value)>,
}

impl LockdownValues for FakeLockdown {
    fn read(&mut self, key: &str, domain: Option<&str>) -> Result<ValueOutcome> {
        self.values
            .get(&(key.to_owned(), domain.map(str::to_owned)))
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unexpected read {key} in {domain:?}"))
    }

    fn write(&mut self, key: &str, domain: Option<&str>, value: Value) -> Result<()> {
        self.writes.push((key.to_owned(), domain.map(str::to_owned), value));
        Ok(())
    }
}

#[test]
fn probe_reports_only_observed_values() {
    let mut source = FakeLockdown::default();
    source.values.insert(
        ("DeviceName".into(), None),
        ValueOutcome::Value(Value::String("Josh's iPhone".into())),
    );
    source.values.insert(
        ("Language".into(), Some("com.apple.international".into())),
        ValueOutcome::Missing,
    );
    source.values.insert(
        ("Locale".into(), Some("com.apple.international".into())),
        ValueOutcome::Rejected("not allowed".into()),
    );
    for definition in DEFINITIONS {
        if !source.values.contains_key(&(definition.key.into(), definition.domain.map(str::to_owned))) {
            source.values.insert(
                (definition.key.into(), definition.domain.map(str::to_owned)),
                ValueOutcome::Missing,
            );
        }
    }

    let capabilities = probe_all(&mut source).expect("probe succeeds");
    assert_eq!(capabilities.len(), DEFINITIONS.len());
    let name = capabilities.iter().find(|capability| capability.id == "device-name").unwrap();
    assert!(name.available_on_this_phone && name.readable);
    assert_eq!(name.value, serde_json::json!("Josh's iPhone"));
    assert_eq!(name.domain, None);
    let language = capabilities.iter().find(|capability| capability.id == "language").unwrap();
    assert!(!language.available_on_this_phone && !language.readable);
    assert_eq!(language.value, serde_json::Value::Null);
    assert!(language.note.as_deref().is_some_and(|note| note.contains("no value")));
    let locale = capabilities.iter().find(|capability| capability.id == "locale").unwrap();
    assert!(locale.note.as_deref().is_some_and(|note| note.contains("rejected")));
    assert!(!capabilities.iter().any(|capability| capability.verified));
}

#[test]
fn read_uses_the_domain_from_the_definition() {
    let mut source = FakeLockdown::default();
    source.values.insert(
        ("Language".into(), Some("com.apple.international".into())),
        ValueOutcome::Value(Value::String("en".into())),
    );
    assert_eq!(read("language", &mut source).unwrap(), serde_json::json!("en"));
    assert!(read("not-a-setting", &mut source).is_err());
    assert!(source.values.keys().all(|(key, _)| key == "Language"));
}

#[test]
fn capability_states_are_distinct() {
    let capability = Capability::new(definition("device-name").unwrap());
    assert!(capability.implemented);
    assert!(!capability.writable);
    assert!(!capability.available_on_this_phone);
    assert!(!capability.verified);
}

#[test]
fn parse_value_keeps_bools_numbers_and_text() {
    assert_eq!(parse_value("true").unwrap(), Value::Boolean(true));
    assert_eq!(parse_value("false").unwrap(), Value::Boolean(false));
    assert_eq!(parse_value("80").unwrap(), Value::Integer(80.into()));
    assert_eq!(parse_value("en_US").unwrap(), Value::String("en_US".into()));
}

#[test]
fn text_render_marks_unknown_values_without_inventing_them() {
    let capability = Capability::new(definition("device-name").unwrap());
    let text = render_text(std::slice::from_ref(&capability));
    assert!(text.starts_with("id\tdomain\treadable\tavailable\tvalue\n"));
    assert!(text.contains("device-name\t(default)\tfalse\tfalse\t-\n"));
}
