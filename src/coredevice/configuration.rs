//! CoreDevice configuration actions: appearance and accessibility knobs.

use anyhow::{Context, Result, bail, ensure};
use std::net::TcpStream;

use crate::coredevice::{CoreDevice, xpc};
use crate::coredevice::xpc::{HEARTBEAT_REQUEST, SERVER_CLIENT, X, XpcConn};
use crate::settings::WriteOutcome;

#[cfg(test)]
mod tests;

const VERSION: &str = "629.3";
const SERVICE: &str = "com.apple.coredevice.configuration";

pub trait XpcTransport {
    fn send(&mut self, body: X, flags: u32) -> Result<()>;
    fn recv_body(&mut self, stream: u32) -> Result<X>;
}

impl XpcTransport for XpcConn<TcpStream> {
    fn send(&mut self, body: X, flags: u32) -> Result<()> {
        XpcConn::send(self, body, flags)
    }

    fn recv_body(&mut self, stream: u32) -> Result<X> {
        XpcConn::recv_body(self, stream)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    pub id: &'static str,
    pub get_action: Option<&'static str>,
    pub set_action: &'static str,
    pub knob: Option<&'static str>,
}

pub const SETTINGS: &[Setting] = &[
    Setting { id: "appearance", get_action: Some("com.apple.coredevice.action.getuserinterfacestyle"), set_action: "com.apple.coredevice.action.setuserinterfacestyle", knob: None },
    Setting { id: "color-filter", get_action: Some("com.apple.coredevice.action.getcolorfilter"), set_action: "com.apple.coredevice.action.setcolorfilter", knob: None },
    Setting { id: "text-size", get_action: Some("com.apple.coredevice.action.getdevicetextsize"), set_action: "com.apple.coredevice.action.setdevicetextsize", knob: None },
    Setting { id: "reduce-motion", get_action: Some("com.apple.coredevice.action.getreducemotion"), set_action: "com.apple.coredevice.action.setreducemotion", knob: Some("reduceMotion") },
    Setting { id: "reduce-transparency", get_action: Some("com.apple.coredevice.action.getreducetransparency"), set_action: "com.apple.coredevice.action.setreducetransparency", knob: Some("reduceTransparency") },
    Setting { id: "show-borders", get_action: Some("com.apple.coredevice.action.getshowborders"), set_action: "com.apple.coredevice.action.setshowborders", knob: Some("showBorders") },
    Setting { id: "increase-contrast", get_action: None, set_action: "com.apple.coredevice.action.setdeviceincreasecontrast", knob: Some("increaseContrast") },
    Setting { id: "liquid-glass-opacity", get_action: None, set_action: "com.apple.coredevice.action.setliquidglassconfiguration", knob: None },
];

pub fn setting(id: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|item| item.id == id)
}

pub struct Configuration<T: XpcTransport> {
    transport: T,
    device_id: String,
}

impl Configuration<XpcConn<TcpStream>> {
    pub fn open(device: &CoreDevice) -> Result<Self> {
        let transport = device.xpc(SERVICE).context("connecting to configuration service")?;
        Ok(Self { transport, device_id: device.rsd().udid.clone() })
    }
}

impl<T: XpcTransport> Configuration<T> {
    fn invoke(&mut self, action: &str, input: X) -> Result<X> {
        let request = xpc::coredevice_action_request(&self.device_id, action, input, VERSION);
        self.transport.send(request, HEARTBEAT_REQUEST)?;
        let response = self.transport.recv_body(SERVER_CLIENT)?;
        if let Some(output) = response.get("CoreDevice.output") {
            return Ok(output.clone());
        }
        match response.get("CoreDevice.error") {
            Some(error) => bail!("configuration action {action} failed: {}", xpc::to_json(error)),
            None => bail!("configuration action {action} returned no output: {}", xpc::to_json(&response)),
        }
    }

    fn read_action(&mut self, id: &str) -> Result<X> {
        let definition = setting(id).with_context(|| format!("unknown setting '{id}'"))?;
        let action = definition.get_action.with_context(|| format!("{id} has no getter"))?;
        self.invoke(action, X::Dict(Default::default()))
    }

    pub fn read(&mut self, id: &str) -> Result<serde_json::Value> {
        match id {
            "appearance" => {
                let output = self.read_action(id)?;
                output
                    .get("style")
                    .and_then(X::as_str)
                    .map(|style| serde_json::Value::String(style.to_owned()))
                    .with_context(|| "appearance response has no style".to_owned())
            }
            "color-filter" => {
                let output = self.read_action(id)?;
                output
                    .get("colorFilter")
                    .map(xpc::to_json)
                    .context("color-filter response has no colorFilter")
            }
            "text-size" => {
                let output = self.read_action(id)?;
                let size = output
                    .get("textSize")
                    .and_then(|value| value.get("size"))
                    .and_then(|value| match value {
                        X::Dict(dictionary) => dictionary.keys().next().cloned(),
                        _ => None,
                    })
                    .context("text-size response has no size name")?;
                Ok(serde_json::Value::String(size))
            }
            "reduce-motion" | "reduce-transparency" | "show-borders" => {
                let definition = setting(id).expect("checked above");
                let knob = definition.knob.expect("knob setting");
                let output = self.read_action(id)?;
                let enabled = output
                    .get(knob)
                    .and_then(|value| value.get("enabled"))
                    .and_then(|value| match value {
                        X::Bool(enabled) => Some(*enabled),
                        _ => None,
                    })
                    .with_context(|| format!("{id} response has no {knob}.enabled"))?;
                Ok(serde_json::Value::Bool(enabled))
            }
            "increase-contrast" | "liquid-glass-opacity" => {
                bail!("{id} has no getter; the write cannot be verified by readback")
            }
            _ => bail!("unknown setting '{id}'"),
        }
    }

    fn input_for(&self, id: &str, text: &str) -> Result<X> {
        let definition = setting(id).with_context(|| format!("unknown setting '{id}'"))?;
        match id {
            "appearance" => {
                ensure!(matches!(text, "light" | "dark"), "appearance must be light or dark");
                Ok(xpc::xdict(vec![("style", text.into())]))
            }
            "reduce-motion" | "reduce-transparency" | "show-borders" | "increase-contrast" => {
                let enabled = match text {
                    "true" => true,
                    "false" => false,
                    _ => bail!("{id} expects true or false"),
                };
                let knob = definition.knob.expect("knob setting");
                Ok(xpc::xdict(vec![(knob, xpc::xdict(vec![("enabled", X::Bool(enabled))]))]))
            }
            "text-size" => {
                ensure!(!text.is_empty(), "text-size must not be empty");
                Ok(xpc::xdict(vec![("textSize", xpc::xdict(vec![("size", xpc::xdict(vec![(text, X::Dict(Default::default()))]))]))]))
            }
            "color-filter" => {
                let enabled = match text {
                    "true" => true,
                    "false" => false,
                    "on" => true,
                    "off" => false,
                    _ => bail!("color-filter expects true/false or on/off"),
                };
                let mut filter = vec![("enabled", X::Bool(enabled))];
                if enabled {
                    bail!("enabling a color filter requires a preset name; use the raw XPC client");
                }
                Ok(xpc::xdict(vec![("colorFilter", X::Dict(filter.drain(..).map(|(key, value)| (key.to_owned(), value)).collect()))]))
            }
            "liquid-glass-opacity" => {
                let opacity: f32 = text.parse().context("opacity must be a number")?;
                ensure!((0.0..=1.0).contains(&opacity), "opacity must be in [0.0, 1.0]");
                Ok(xpc::xdict(vec![("configuration", xpc::xdict(vec![("opacity", X::F64(opacity as f64))]))]))
            }
            _ => bail!("unknown setting '{id}'"),
        }
    }

    fn expected_from_input(&self, id: &str, input: &X) -> Result<serde_json::Value> {
        match id {
            "appearance" => input
                .get("style")
                .map(xpc::to_json)
                .context("appearance input has no style"),
            "reduce-motion" | "reduce-transparency" | "show-borders" | "increase-contrast" => {
                let knob = setting(id).and_then(|item| item.knob).context("knob setting")?;
                input
                    .get(knob)
                    .and_then(|value| value.get("enabled"))
                    .map(xpc::to_json)
                    .with_context(|| format!("{id} input has no {knob}.enabled"))
            }
            "text-size" => {
                let name = input
                    .get("textSize")
                    .and_then(|value| value.get("size"))
                    .and_then(|value| match value {
                        X::Dict(dictionary) => dictionary.keys().next().cloned(),
                        _ => None,
                    })
                    .context("text-size input has no size name")?;
                Ok(serde_json::Value::String(name))
            }
            "color-filter" => input.get("colorFilter").map(xpc::to_json).context("color-filter input has no colorFilter"),
            _ => bail!("{id} has no verifiable expected value"),
        }
    }

    pub fn write(&mut self, id: &str, text: &str) -> Result<WriteOutcome> {
        let definition = setting(id).with_context(|| format!("unknown setting '{id}'"))?;
        let original = match self.read(id) {
            Ok(value) => value,
            Err(_) if definition.get_action.is_none() => serde_json::Value::Null,
            Err(error) => return Err(error),
        };
        let input = self.input_for(id, text)?;
        let requested = xpc::to_json(&input);
        self.invoke(definition.set_action, input.clone())?;
        if definition.get_action.is_none() {
            return Ok(WriteOutcome {
                id: id.to_owned(),
                original,
                requested,
                observed: serde_json::Value::Null,
                applied: true,
                verified: false,
                note: Some("no getter is implemented; readback verification is unavailable".to_owned()),
            });
        }
        let observed = self.read(id)?;
        let expected = self.expected_from_input(id, &input)?;
        let verified = observed == expected;
        Ok(WriteOutcome {
            id: id.to_owned(),
            original,
            requested,
            observed: observed.clone(),
            applied: true,
            verified,
            note: if verified { None } else { Some("the device accepted the write but readback differs".to_owned()) },
        })
    }
}
