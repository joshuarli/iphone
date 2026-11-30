//! Screenshot, pasteboard, app and rotation clients over the CoreDevice tunnel.

use anyhow::{Context, Result, bail, ensure};
use std::net::TcpStream;

use crate::coredevice::{CoreDevice, xpc};
use crate::coredevice::xpc::{HEARTBEAT_REQUEST, SERVER_CLIENT, X, XpcConn};
use crate::coredevice::configuration::XpcTransport;

#[cfg(test)]
mod tests;

const VERSION: &str = "629.3";
pub const SCREENSHOT_SERVICE: &str = "com.apple.coredevice.screencaptureservice";
pub const PASTEBOARD_SERVICE: &str = "com.apple.coredevice.pasteboardservice";
pub const APP_SERVICE: &str = "com.apple.coredevice.appservice";
pub const ORIENTATION_SERVICE: &str = "com.apple.coredevice.devicecontrol";
const TEXT_UTIS: [&str; 3] = ["public.utf8-plain-text", "public.plain-text", "public.text"];

pub struct CoreService<T: XpcTransport> {
    transport: T,
    device_id: String,
}

impl CoreService<XpcConn<TcpStream>> {
    pub fn open(device: &CoreDevice, service: &str) -> Result<Self> {
        let transport = device.xpc(service).with_context(|| format!("connecting to {service}"))?;
        Ok(Self { transport, device_id: device.rsd().udid.clone() })
    }
}

impl<T: XpcTransport> CoreService<T> {
    fn invoke(&mut self, feature: Option<&str>, action: Option<&str>, input: X) -> Result<X> {
        let request = xpc::coredevice_invoke_request(&self.device_id, feature, action, input, VERSION);
        self.transport.send(request, HEARTBEAT_REQUEST)?;
        let response = self.transport.recv_body(SERVER_CLIENT)?;
        self.output(response)
    }

    fn output(&self, response: X) -> Result<X> {
        if let Some(output) = response.get("CoreDevice.output") {
            return Ok(output.clone());
        }
        match response.get("CoreDevice.error") {
            Some(error) => bail!("CoreDevice call failed: {}", xpc::to_json(error)),
            None => bail!("CoreDevice call returned no output"),
        }
    }

    fn raw(&mut self, message: X) -> Result<X> {
        self.transport.send(message, HEARTBEAT_REQUEST)?;
        self.transport.recv_body(SERVER_CLIENT)
    }

    pub fn screenshot(&mut self, format: &str) -> Result<Vec<u8>> {
        ensure!(matches!(format, "png" | "jpeg"), "screenshot format must be png or jpeg");
        let output = self.invoke(
            Some("com.apple.coredevice.feature.capturescreenshot"),
            Some("com.apple.coredevice.action.capturescreenshot"),
            xpc::xdict(vec![("requestedFormat", format.into())]),
        )?;
        match output.get("image") {
            Some(X::Data(bytes)) => Ok(bytes.clone()),
            Some(_) => bail!("screenshot image was not data"),
            None => bail!("screenshot response had no image"),
        }
    }

    pub fn clipboard_get(&mut self) -> Result<Option<String>> {
        let reply = self.raw(xpc::xdict(vec![
            ("command", "PULL".into()),
            ("pasteboardName", "general".into()),
            ("dataPolicy", xpc::xdict(vec![("allResolved", X::Dict(Default::default()))])),
        ]))?;
        let snapshot = reply.get("pasteboard").unwrap_or(&reply);
        let items = match snapshot.get("items") {
            Some(X::Array(items)) => items,
            _ => return Ok(None),
        };
        for item in items {
            let data = item.get("data").and_then(|value| match value {
                X::Dict(dictionary) => Some(dictionary),
                _ => None,
            });
            let Some(data) = data else { continue };
            for uti in TEXT_UTIS {
                let bytes = data
                    .get(uti)
                    .and_then(|value| value.get("data"))
                    .and_then(|value| match value {
                        X::Data(bytes) => Some(bytes),
                        _ => None,
                    });
                if let Some(bytes) = bytes
                    && let Ok(text) = std::str::from_utf8(bytes)
                {
                    return Ok(Some(text.to_owned()));
                }
            }
        }
        Ok(None)
    }

    pub fn clipboard_set(&mut self, text: &str) -> Result<()> {
        let types = X::Array(TEXT_UTIS.iter().map(|uti| X::Str((*uti).to_owned())).collect());
        let data: std::collections::BTreeMap<String, X> = TEXT_UTIS
            .iter()
            .map(|uti| ((*uti).to_owned(), xpc::xdict(vec![("data", X::Data(text.as_bytes().to_vec()))])))
            .collect();
        let item = xpc::xdict(vec![("types", types), ("data", X::Dict(data))]);
        let reply = self.raw(xpc::xdict(vec![
            ("command", "SET".into()),
            ("pasteboardName", "general".into()),
            ("items", X::Array(vec![item])),
            ("sourceMetadata", X::Null),
        ]))?;
        if reply.get("command").and_then(X::as_str) != Some("SET_REPLY") {
            bail!("clipboard write was not acknowledged: {}", xpc::to_json(&reply));
        }
        Ok(())
    }

    pub fn app_list(&mut self) -> Result<X> {
        self.invoke(
            Some("com.apple.coredevice.feature.listapps"),
            None,
            xpc::xdict(vec![
                ("includeAppClips", X::Bool(false)),
                ("includeRemovableApps", X::Bool(false)),
                ("includeHiddenApps", X::Bool(false)),
                ("includeInternalApps", X::Bool(false)),
                ("includeDefaultApps", X::Bool(true)),
                ("includeAppGroupIdentifiers", X::Bool(false)),
                ("includeContainerPaths", X::Bool(false)),
                ("requireContainerAccess", X::Bool(false)),
            ]),
        )
    }

    pub fn app_launch(&mut self, bundle_id: &str) -> Result<X> {
        self.launch(bundle_id, None)
    }

    pub fn launch_url(&mut self, bundle_id: &str, url: &str) -> Result<X> {
        self.launch(bundle_id, Some(url))
    }

    fn launch(&mut self, bundle_id: &str, url: Option<&str>) -> Result<X> {
        let mut platform_options = Vec::new();
        plist::Value::Dictionary(Default::default())
            .to_writer_xml(&mut platform_options)
            .context("encoding platform options")?;
        let mut options = vec![
            ("arguments", X::Array(vec![])),
            ("environmentVariables", X::Dict(Default::default())),
            ("standardIOUsesPseudoterminals", X::Bool(true)),
            ("startStopped", X::Bool(false)),
            ("terminateExisting", X::Bool(false)),
            ("user", xpc::xdict(vec![("active", X::Bool(true))])),
            ("platformSpecificOptions", X::Data(platform_options)),
            ("workingDirectory", X::Null),
        ];
        if let Some(url) = url {
            options.push(("payloadURL", xpc::xdict(vec![("relative", url.into())])));
        }
        let output = self.invoke(
            Some("com.apple.coredevice.feature.launchapplication"),
            None,
            xpc::xdict(vec![
                (
                    "applicationSpecifier",
                    xpc::xdict(vec![("bundleIdentifier", xpc::xdict(vec![("_0", bundle_id.into())]))]),
                ),
                ("options", X::Dict(options.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())),
                ("standardIOIdentifiers", X::Dict(Default::default())),
            ]),
        )?;
        output
            .get("processToken")
            .cloned()
            .context("launch response had no processToken")
    }

    pub fn orientation_rotate(&mut self, direction: &str) -> Result<X> {
        ensure!(matches!(direction, "left" | "right"), "rotation must be left or right");
        let reply = self.raw(xpc::xdict(vec![
            ("featureIdentifier", "com.apple.coredevice.feature.remote.devicecontrol.orientation".into()),
            ("messageType", "OrientationRequest".into()),
            (
                "payload",
                xpc::xdict(vec![("rotate", xpc::xdict(vec![("_0", direction.into())]))]),
            ),
        ]))?;
        ensure!(
            reply.get("currentDeviceOrientation").is_some()
                && reply.get("currentDeviceNonFlatOrientation").is_some()
                && reply.get("currentDeviceOrientationLocked").is_some(),
            "rotation reply did not report the resulting orientation"
        );
        Ok(reply)
    }
}

pub fn shortcuts_url(name: &str, input: &str) -> String {
    format!(
        "shortcuts://run-shortcut?name={}&input=text&text={}",
        percent_encode(name),
        percent_encode(input)
    )
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn image_header_is_valid(bytes: &[u8], format: &str) -> bool {
    match format {
        "png" => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
        "jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        _ => false,
    }
}
