//! Declared settings and their observed capabilities.
//!
//! A capability never claims more than was observed: a missing value is not a
//! value, and a sent write is not a verified result.

use anyhow::{Context, Result, bail, ensure};
use plist::Value;

use crate::device::lockdown::Lockdown;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Lockdown,
    CoreDevice,
}

#[derive(Clone, Copy, Debug)]
pub struct Definition {
    pub id: &'static str,
    pub domain: Option<&'static str>,
    pub key: &'static str,
    pub transport: Transport,
    pub write_evidence: bool,
}

pub const DEFINITIONS: &[Definition] = &[
    Definition { id: "device-name", domain: None, key: "DeviceName", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "language", domain: Some("com.apple.international"), key: "Language", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "locale", domain: Some("com.apple.international"), key: "Locale", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "time-zone", domain: None, key: "TimeZone", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "uses-24-hour-clock", domain: None, key: "Uses24HourClock", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "assistive-touch", domain: Some("com.apple.Accessibility"), key: "AssistiveTouchEnabledByiTunes", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "voiceover", domain: Some("com.apple.Accessibility"), key: "VoiceOverTouchEnabledByiTunes", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "display-inversion", domain: Some("com.apple.Accessibility"), key: "InvertDisplayEnabledByiTunes", transport: Transport::Lockdown, write_evidence: true },
    Definition { id: "developer-mode", domain: Some("com.apple.security.mac.amfi"), key: "DeveloperModeStatus", transport: Transport::Lockdown, write_evidence: false },
    Definition { id: "appearance", domain: None, key: "com.apple.coredevice.action.getuserinterfacestyle", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "color-filter", domain: None, key: "com.apple.coredevice.action.getcolorfilter", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "text-size", domain: None, key: "com.apple.coredevice.action.getdevicetextsize", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "reduce-motion", domain: None, key: "com.apple.coredevice.action.getreducemotion", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "reduce-transparency", domain: None, key: "com.apple.coredevice.action.getreducetransparency", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "show-borders", domain: None, key: "com.apple.coredevice.action.getshowborders", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "increase-contrast", domain: None, key: "com.apple.coredevice.action.setdeviceincreasecontrast", transport: Transport::CoreDevice, write_evidence: true },
    Definition { id: "liquid-glass-opacity", domain: None, key: "com.apple.coredevice.action.setliquidglassconfiguration", transport: Transport::CoreDevice, write_evidence: true },
];

pub fn definition(id: &str) -> Option<&'static Definition> {
    DEFINITIONS.iter().find(|definition| definition.id == id)
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueOutcome {
    Value(Value),
    Missing,
    Rejected(String),
}

pub trait LockdownValues {
    fn read(&mut self, key: &str, domain: Option<&str>) -> Result<ValueOutcome>;
    fn write(&mut self, key: &str, domain: Option<&str>, value: Value) -> Result<()>;
}

impl LockdownValues for Lockdown {
    fn read(&mut self, key: &str, domain: Option<&str>) -> Result<ValueOutcome> {
        let response = self.get_value_request(key, domain)?;
        if let Some(reason) = response.get("Error").and_then(Value::as_string) {
            return Ok(ValueOutcome::Rejected(reason.to_owned()));
        }
        match response.get("Value") {
            Some(value) => Ok(ValueOutcome::Value(value.clone())),
            None => Ok(ValueOutcome::Missing),
        }
    }

    fn write(&mut self, key: &str, domain: Option<&str>, value: Value) -> Result<()> {
        self.set_value_domain(key, value, domain)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Capability {
    pub id: String,
    pub domain: Option<String>,
    pub key: String,
    pub transport: &'static str,
    pub implemented: bool,
    pub available_on_this_phone: bool,
    pub readable: bool,
    pub writable: bool,
    pub verified: bool,
    pub value: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn transport_name(transport: Transport) -> &'static str {
    match transport {
        Transport::Lockdown => "lockdown",
        Transport::CoreDevice => "coredevice",
    }
}

pub fn value_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Boolean(value) => serde_json::Value::Bool(*value),
        Value::Integer(value) => serde_json::json!((*value).as_signed()),
        Value::Real(value) => serde_json::json!(value),
        Value::String(value) => serde_json::Value::String(value.clone()),
        Value::Array(values) => serde_json::Value::Array(values.iter().map(value_to_json).collect()),
        Value::Dictionary(dictionary) => serde_json::Value::Object(
            dictionary.iter().map(|(key, value)| (key.clone(), value_to_json(value))).collect(),
        ),
        Value::Data(bytes) => serde_json::Value::String(format!("<{} bytes>", bytes.len())),
        Value::Date(date) => serde_json::Value::String(format!("{date:?}")),
        Value::Uid(uid) => serde_json::json!(uid),
        _ => serde_json::Value::Null,
    }
}

impl Capability {
    fn new(definition: &Definition) -> Self {
        Self {
            id: definition.id.to_owned(),
            domain: definition.domain.map(str::to_owned),
            key: definition.key.to_owned(),
            transport: transport_name(definition.transport),
            implemented: true,
            available_on_this_phone: false,
            readable: false,
            writable: definition.write_evidence,
            verified: false,
            value: serde_json::Value::Null,
            note: None,
        }
    }

    fn observe(&mut self, outcome: ValueOutcome) {
        match outcome {
            ValueOutcome::Value(value) => {
                self.available_on_this_phone = true;
                self.readable = true;
                self.value = value_to_json(&value);
            }
            ValueOutcome::Missing => {
                self.note = Some("the device reported no value for this key".to_owned());
            }
            ValueOutcome::Rejected(reason) => {
                self.note = Some(format!("the device rejected the read: {reason}"));
            }
        }
    }
}

pub fn probe_all<S: LockdownValues>(source: &mut S) -> Result<Vec<Capability>> {
    let mut capabilities = Vec::with_capacity(DEFINITIONS.len());
    for definition in DEFINITIONS {
        let Some(outcome) = probe_definition(definition, source)? else {
            continue;
        };
        let mut capability = Capability::new(definition);
        capability.observe(outcome);
        capabilities.push(capability);
    }
    Ok(capabilities)
}

fn probe_definition<S: LockdownValues>(
    definition: &Definition,
    source: &mut S,
) -> Result<Option<ValueOutcome>> {
    match definition.transport {
        Transport::Lockdown => source
            .read(definition.key, definition.domain)
            .with_context(|| format!("reading {}", definition.id))
            .map(Some),
        Transport::CoreDevice => Ok(None),
    }
}

pub fn coredevice_unavailable(reason: &str) -> Vec<Capability> {
    DEFINITIONS
        .iter()
        .filter(|definition| definition.transport == Transport::CoreDevice)
        .map(|definition| {
            let mut capability = Capability::new(definition);
            capability.note = Some(reason.to_owned());
            capability
        })
        .collect()
}

pub fn probe_coredevice<T: crate::coredevice::configuration::XpcTransport>(
    client: &mut crate::coredevice::configuration::Configuration<T>,
) -> Result<Vec<Capability>> {
    let mut capabilities = Vec::new();
    for definition in DEFINITIONS {
        if definition.transport != Transport::CoreDevice {
            continue;
        }
        let mut capability = Capability::new(definition);
        let setting = crate::coredevice::configuration::setting(definition.id)
            .with_context(|| format!("{} is not in the configuration catalog", definition.id))?;
        if setting.get_action.is_none() {
            capability.note = Some("the device exposes no getter; readback verification is unavailable".to_owned());
        } else {
            match client.read(definition.id) {
                Ok(value) => {
                    capability.available_on_this_phone = true;
                    capability.readable = true;
                    capability.value = value;
                }
                Err(error) => {
                    capability.note = Some(format!("the device rejected the read: {error}"));
                }
            }
        }
        capabilities.push(capability);
    }
    Ok(capabilities)
}

pub fn read<S: LockdownValues>(id: &str, source: &mut S) -> Result<serde_json::Value> {
    let definition = definition(id).with_context(|| format!("unknown setting '{id}'"))?;
    ensure_lockdown(definition)?;
    match source
        .read(definition.key, definition.domain)
        .with_context(|| format!("reading {}", definition.id))?
    {
        ValueOutcome::Value(value) => Ok(value_to_json(&value)),
        ValueOutcome::Missing => bail!("{} has no value on this phone", definition.id),
        ValueOutcome::Rejected(reason) => bail!("the device rejected reading {}: {reason}", definition.id),
    }
}

pub fn read_raw<S: LockdownValues>(id: &str, source: &mut S) -> Result<Value> {
    let definition = definition(id).with_context(|| format!("unknown setting '{id}'"))?;
    ensure_lockdown(definition)?;
    match source
        .read(definition.key, definition.domain)
        .with_context(|| format!("reading {}", definition.id))?
    {
        ValueOutcome::Value(value) => Ok(value),
        ValueOutcome::Missing => bail!("{} has no value on this phone", definition.id),
        ValueOutcome::Rejected(reason) => bail!("the device rejected reading {}: {reason}", definition.id),
    }
}

fn coerce_value(definition: &Definition, value: Value) -> Value {
    if matches!(definition.id, "assistive-touch" | "voiceover" | "display-inversion")
        && let Value::Boolean(enabled) = value
    {
        return Value::Integer(i64::from(enabled).into());
    }
    value
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct WriteOutcome {
    pub id: String,
    pub original: serde_json::Value,
    pub requested: serde_json::Value,
    pub observed: serde_json::Value,
    pub applied: bool,
    pub verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub fn apply<S: LockdownValues, V: LockdownValues>(
    id: &str,
    text: &str,
    writer: &mut S,
    verifier: &mut V,
) -> Result<WriteOutcome> {
    let definition = definition(id).with_context(|| format!("unknown setting '{id}'"))?;
    ensure_lockdown(definition)?;
    ensure!(definition.write_evidence, "{} has no write path", definition.id);
    let original = read_raw(id, writer)?;
    let requested = coerce_value(definition, parse_value(text)?);
    let observed_original = value_to_json(&original);
    let requested_json = value_to_json(&requested);
    if original == requested {
        return Ok(WriteOutcome {
            id: definition.id.to_owned(),
            original: observed_original.clone(),
            requested: requested_json,
            observed: observed_original,
            applied: false,
            verified: true,
            note: Some("already at the requested value; no write sent".to_owned()),
        });
    }

    writer.write(definition.key, definition.domain, requested.clone())?;
    let observed_value = read_raw(id, verifier)?;
    let observed = value_to_json(&observed_value);
    let verified = observed_value == requested;
    Ok(WriteOutcome {
        id: definition.id.to_owned(),
        original: observed_original,
        requested: requested_json,
        observed: observed.clone(),
        applied: true,
        verified,
        note: if verified {
            None
        } else {
            Some("the device accepted the write but readback differs".to_owned())
        },
    })
}

pub fn parse_value(text: &str) -> Result<Value> {
    match text {
        "true" => Ok(Value::Boolean(true)),
        "false" => Ok(Value::Boolean(false)),
        _ => match text.parse::<i64>() {
            Ok(number) => Ok(Value::Integer(number.into())),
            Err(_) => Ok(Value::String(text.to_owned())),
        },
    }
}

fn ensure_lockdown(definition: &Definition) -> Result<()> {
    if definition.transport != Transport::Lockdown {
        bail!("{} is a {} setting and is not available here", definition.id, transport_name(definition.transport));
    }
    Ok(())
}

pub fn render_text(capabilities: &[Capability]) -> String {
    let mut out = String::from("id\tdomain\treadable\tavailable\tvalue\n");
    for capability in capabilities {
        let domain = capability.domain.as_deref().unwrap_or("(default)");
        let value = match &capability.value {
            serde_json::Value::Null => "-".to_owned(),
            other => other.to_string(),
        };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            capability.id, domain, capability.readable, capability.available_on_this_phone, value
        ));
    }
    out
}
