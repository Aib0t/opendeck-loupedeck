use log::info;
use serialport::SerialPortInfo;

pub const DEVICE_NAMESPACE: &str = "ld";

//for testing purposes
// pub const DEVICE_NAME: &str = "live-v2-test12";
pub const DEVICE_NAME: &str = "live-v2";

pub struct CandidateDevice {
    // our unique id
    pub id: String,
    // serial port, most likely a "/dev/ttyACM0"
    pub port_name: String,
}
pub fn sanitize_port_for_id(port: &str) -> String {
    port.replace("/dev/serial/by-id/", "")
        .replace("/dev/", "")
        .replace("\\", "_")
        .replace("/", "_")
}

/// Get the port to use for Loupedeck connection.
pub fn get_loupedeck_port() -> Option<String> {
    if let Ok(port) = std::env::var("LOUPEDECK_PORT") {
        if !port.is_empty() {
            info!("Using LOUPEDECK_PORT override: {}", port);
            return Some(port);
        }
    }
    None
}

/// Convert a serial port info to a CandidateDevice.
pub fn port_to_candidate(port_info: SerialPortInfo) -> Option<CandidateDevice> {
    let port_name = port_info.port_name.clone();

    let stable_suffix = match &port_info.port_type {
        serialport::SerialPortType::UsbPort(usb) => {
            // Real Loupedeck Live v2 USB VID/PID from udev
            // ID_VENDOR_ID=2ec2, ID_MODEL_ID=0004.
            if usb.vid != 0x2ec2 || usb.pid != 0x0004 {
                return None;
            }

            usb.serial_number
                .clone()
                .unwrap_or_else(|| format!("{:04x}_{:04x}", usb.vid, usb.pid))
        }
        _ => sanitize_port_for_id(&port_name),
    };

    let id = format!("{}-{}-{}", DEVICE_NAMESPACE, DEVICE_NAME, stable_suffix);

    Some(CandidateDevice { id, port_name })
}

/// Check if a serial port looks like a Loupedeck device. Left a lot to desire, but will do for now
pub fn is_loupedeck_port(port_info: &SerialPortInfo) -> bool {
    if let serialport::SerialPortType::UsbPort(usb) = &port_info.port_type {
        return usb.vid == 0x2ec2 && usb.pid == 0x0004;
    }

    let port_name = &port_info.port_name;

    // Fallback for platforms/backends that do not expose UsbPort metadata.
    if port_name.starts_with("/dev/ttyACM") || port_name.starts_with("/dev/ttyUSB") {
        return true;
    }

    if port_name.starts_with("/dev/cu.usb") {
        return true;
    }

    if cfg!(target_os = "windows") && port_name.starts_with("COM") {
        return true;
    }

    false
}

/// Scan for available serial ports that could be Loupedeck devices.
pub async fn find_loupedeck_ports() -> Result<Vec<CandidateDevice>, String> {
    let ports =
        serialport::available_ports().map_err(|e| format!("Failed to list serial ports: {}", e))?;

    let mut candidates = Vec::new();

    for port in ports {
        if is_loupedeck_port(&port) {
            if let Some(candidate) = port_to_candidate(port) {
                candidates.push(candidate);
            }
        }
    }

    Ok(candidates)
}
