//! How bytes get to the device. The link logic only sees [`Transport`], so a
//! BLE transport (the ESP32-S3 has BLE) could be added later without touching
//! anything else.

use std::io;
use std::time::Duration;

pub trait Transport: Send {
    /// Shown in the UI, e.g. "COM5" or "Mock device".
    fn name(&self) -> String;
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    /// Read whatever arrived. Returns `Ok(0)` after a short timeout with no
    /// data; an `Err` means the device is gone.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// USB CDC-ACM virtual COM port (what the firmware's `cdc.rs` will expose).
pub struct SerialTransport {
    port: Box<dyn serialport::SerialPort>,
    name: String,
}

impl SerialTransport {
    pub fn open(name: &str) -> io::Result<Self> {
        // Baud rate is meaningless for USB CDC but the API wants one.
        let mut port = serialport::new(name, 115_200)
            .timeout(Duration::from_millis(10))
            .open()
            .map_err(io::Error::other)?;
        // Many CDC stacks (embassy-usb included) only send data once the
        // host asserts DTR, like a terminal program does.
        let _ = port.write_data_terminal_ready(true);
        Ok(Self { port, name: name.to_string() })
    }
}

impl Transport for SerialTransport {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        io::Write::write_all(&mut self.port, data)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match io::Read::read(&mut self.port, buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct PortInfo {
    pub name: String,
    pub description: String,
    /// True when the port looks like a Geist (Espressif VID + "Geist" product).
    pub is_geist: bool,
}

pub fn list_ports() -> Vec<PortInfo> {
    let ports = serialport::available_ports().unwrap_or_default();
    ports
        .into_iter()
        .map(|p| {
            let (description, is_geist) = match &p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let product = u.product.clone().unwrap_or_default();
                    let geist = u.vid == geist_protocol::USB_VID
                        && product.to_lowercase().contains(&geist_protocol::USB_PRODUCT.to_lowercase());
                    (format!("USB {:04X}:{:04X} {}", u.vid, u.pid, product).trim().to_string(), geist)
                }
                _ => ("Serial port".to_string(), false),
            };
            PortInfo { name: p.port_name, description, is_geist }
        })
        .collect()
}
