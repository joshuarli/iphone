use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

type Key = (String, Option<String>);
type Shared = Rc<RefCell<BTreeMap<Key, ValueOutcome>>>;
type Writes = Rc<RefCell<Vec<(String, Option<String>, Value)>>>;

#[derive(Clone, Default)]
struct FakeLockdown {
    values: Shared,
    writes: Writes,
}

impl FakeLockdown {
    fn pair() -> (Self, Self) {
        let values = Rc::new(RefCell::new(BTreeMap::new()));
        let writes = Rc::new(RefCell::new(Vec::new()));
        (
            Self { values: values.clone(), writes: writes.clone() },
            Self { values, writes },
        )
    }

    fn insert(&self, key: &str, domain: Option<&str>, outcome: ValueOutcome) {
        self.values.borrow_mut().insert((key.to_owned(), domain.map(str::to_owned)), outcome);
    }
}

impl LockdownValues for FakeLockdown {
    fn read(&mut self, key: &str, domain: Option<&str>) -> Result<ValueOutcome> {
        self.values
            .borrow()
            .get(&(key.to_owned(), domain.map(str::to_owned)))
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unexpected read {key} in {domain:?}"))
    }

    fn write(&mut self, key: &str, domain: Option<&str>, value: Value) -> Result<()> {
        self.writes.borrow_mut().push((key.to_owned(), domain.map(str::to_owned), value.clone()));
        self.values.borrow_mut().insert(
            (key.to_owned(), domain.map(str::to_owned)),
            ValueOutcome::Value(value),
        );
        Ok(())
    }
}

#[test]
fn probe_reports_only_observed_values() {
    let (mut source, _) = FakeLockdown::pair();
    source.insert("DeviceName", None, ValueOutcome::Value(Value::String("Josh's iPhone".into())));
    source.insert(
        "Language",
        Some("com.apple.international"),
        ValueOutcome::Missing,
    );
    source.insert(
        "Locale",
        Some("com.apple.international"),
        ValueOutcome::Rejected("not allowed".into()),
    );
    for item in DEFINITIONS {
        let key = (item.key.to_owned(), item.domain.map(str::to_owned));
        if !source.values.borrow().contains_key(&key) {
            source.insert(item.key, item.domain, ValueOutcome::Missing);
        }
    }

    let capabilities = probe_all(&mut source).expect("probe succeeds");
    assert_eq!(capabilities.len(), DEFINITIONS.iter().filter(|item| item.transport == Transport::Lockdown).count());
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
    let (mut source, _) = FakeLockdown::pair();
    source.insert(
        "Language",
        Some("com.apple.international"),
        ValueOutcome::Value(Value::String("en".into())),
    );
    assert_eq!(read("language", &mut source).unwrap(), serde_json::json!("en"));
    assert!(read("not-a-setting", &mut source).is_err());
    assert!(source.values.borrow().keys().all(|(key, _)| key == "Language"));
}

#[test]
fn apply_writes_once_and_verifies_by_readback() {
    let (mut writer, mut verifier) = FakeLockdown::pair();
    writer.insert("DeviceName", None, ValueOutcome::Value(Value::String("Old".into())));
    let outcome = apply("device-name", "New", &mut writer, &mut verifier).unwrap();
    assert!(outcome.applied && outcome.verified);
    assert_eq!(outcome.original, serde_json::json!("Old"));
    assert_eq!(outcome.observed, serde_json::json!("New"));
    assert_eq!(writer.writes.borrow().len(), 1);

    let unchanged = apply("device-name", "New", &mut writer, &mut verifier).unwrap();
    assert!(!unchanged.applied && unchanged.verified);
    assert_eq!(writer.writes.borrow().len(), 1);
}

#[test]
fn apply_verifies_against_a_fresh_session_when_the_writer_is_stale() {
    struct StaleWriter {
        local: ValueOutcome,
        values: Shared,
    }
    impl LockdownValues for StaleWriter {
        fn read(&mut self, _: &str, _: Option<&str>) -> Result<ValueOutcome> {
            Ok(self.local.clone())
        }
        fn write(&mut self, key: &str, domain: Option<&str>, value: Value) -> Result<()> {
            self.values.borrow_mut().insert(
                (key.to_owned(), domain.map(str::to_owned)),
                ValueOutcome::Value(value),
            );
            Ok(())
        }
    }

    let (_, mut verifier) = FakeLockdown::pair();
    verifier.insert("DeviceName", None, ValueOutcome::Value(Value::String("Old".into())));
    let mut writer = StaleWriter {
        local: ValueOutcome::Value(Value::String("Old".into())),
        values: verifier.values.clone(),
    };
    let outcome = apply("device-name", "New", &mut writer, &mut verifier).unwrap();
    assert!(outcome.applied && outcome.verified, "fresh session must decide verification");
    assert_eq!(outcome.observed, serde_json::json!("New"));
}

#[test]
fn apply_coerces_accessibility_bools_to_integers() {
    let (mut writer, mut verifier) = FakeLockdown::pair();
    writer.insert(
        "AssistiveTouchEnabledByiTunes",
        Some("com.apple.Accessibility"),
        ValueOutcome::Value(Value::Integer(0.into())),
    );
    let outcome = apply("assistive-touch", "true", &mut writer, &mut verifier).unwrap();
    assert!(outcome.verified);
    assert_eq!(writer.writes.borrow()[0].2, Value::Integer(1.into()));
}

#[test]
fn apply_reports_unverified_when_readback_differs() {
    struct Stubborn {
        value: ValueOutcome,
    }
    impl LockdownValues for Stubborn {
        fn read(&mut self, _: &str, _: Option<&str>) -> Result<ValueOutcome> {
            Ok(self.value.clone())
        }
        fn write(&mut self, _: &str, _: Option<&str>, _: Value) -> Result<()> {
            Ok(())
        }
    }
    let mut writer = Stubborn { value: ValueOutcome::Value(Value::String("unchanged".into())) };
    let mut verifier = Stubborn { value: ValueOutcome::Value(Value::String("different".into())) };
    let outcome = apply("device-name", "wanted", &mut writer, &mut verifier).unwrap();
    assert!(outcome.applied && !outcome.verified);
    assert!(outcome.note.as_deref().is_some_and(|note| note.contains("readback differs")));
}

#[test]
fn unavailable_coredevice_settings_are_listed_without_values() {
    let capabilities = coredevice_unavailable("service is not advertised");
    assert_eq!(capabilities.len(), DEFINITIONS.iter().filter(|item| item.transport == Transport::CoreDevice).count());
    for capability in capabilities {
        assert!(capability.implemented);
        assert!(!capability.available_on_this_phone && !capability.readable && !capability.verified);
        assert_eq!(capability.value, serde_json::Value::Null);
        assert!(capability.note.as_deref().is_some_and(|note| note.contains("not advertised")));
    }
}

#[test]
fn capability_states_are_distinct() {
    let capability = Capability::new(definition("device-name").unwrap());
    assert!(capability.implemented && capability.writable);
    assert!(!capability.available_on_this_phone);
    assert!(!capability.verified);
    let read_only = Capability::new(definition("developer-mode").unwrap());
    assert!(!read_only.writable);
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
