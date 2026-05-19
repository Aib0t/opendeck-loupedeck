use image::{DynamicImage, Rgb, RgbImage};
use log::{debug, error, info, trace, warn};
use serial2_tokio::SerialPort;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};

use crate::events::{parse_loupedeck_packet, LoupedeckEvent};

//Errors
#[derive(Debug)]
pub enum LoupedeckError {
    Serial(String),
    InvalidHandshake,
    InvalidPacket,
    ImageConversion(String),
    ChannelClosed,
}

impl std::fmt::Display for LoupedeckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoupedeckError::Serial(e) => write!(f, "Serial error: {}", e),
            LoupedeckError::InvalidHandshake => write!(f, "Invalid handshake response"),
            LoupedeckError::InvalidPacket => write!(f, "Invalid packet received"),
            LoupedeckError::ImageConversion(s) => write!(f, "Image conversion error: {}", s),
            LoupedeckError::ChannelClosed => write!(f, "Command channel closed"),
        }
    }
}

impl std::error::Error for LoupedeckError {}

/// Internal draw command queued for processing
#[derive(Debug)]
struct DrawCommand {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    data: Vec<u8>,
}

/// Shared state for LoupedeckDevice
struct LoupedeckDeviceInner {
    channel: tokio::sync::Mutex<Option<Arc<SerialChannel>>>,
    packet_id: Arc<AtomicU8>,
    draw_tx: mpsc::UnboundedSender<DrawCommand>,
    event_rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<LoupedeckEvent>>,
    connected: AtomicBool,
    reader_handle: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    draw_handle: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// A serial channel with one reader task and serialized writes.
struct SerialChannel {
    port: SerialPort,
    write_lock: Mutex<()>,
}

impl SerialChannel {
    fn new(port: SerialPort) -> Self {
        Self {
            port,
            write_lock: Mutex::new(()),
        }
    }

    async fn read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.port.read(buf).await
    }

    async fn write_all(&self, buf: &[u8]) -> std::io::Result<()> {
        let _guard = self.write_lock.lock().await;
        self.port.write_all(buf).await
    }

    fn discard_buffers(&self) -> std::io::Result<()> {
        self.port.discard_buffers()
    }

    fn set_dtr(&self, state: bool) -> std::io::Result<()> {
        self.port.set_dtr(state)
    }

    fn set_rts(&self, state: bool) -> std::io::Result<()> {
        self.port.set_rts(state)
    }
}

/// Loupedeck device transport layer.
#[derive(Clone)]
pub struct LoupedeckDevice {
    port: String,
    inner: Arc<LoupedeckDeviceInner>,
}

impl LoupedeckDevice {
    /// Connect to a Loupedeck device on the given serial port.
    pub async fn connect(port: &str) -> Result<Self, LoupedeckError> {
        let port = port.to_string();
        info!("Connecting to Loupedeck on port: {}", port);

        // Loupedeck Live presents as a CDC-ACM serial device.
        let serial_port = SerialPort::open(&port, 115200).map_err(|e| {
            LoupedeckError::Serial(format!("Failed to open serial port {}: {}", port, e))
        })?;

        let channel = Arc::new(SerialChannel::new(serial_port));

        // this POTENTIALLY makes the connection more reliable
        //TODO: check how loupdeck-rs did it
        let _ = channel.set_dtr(true);
        let _ = channel.set_rts(true);
        let _ = channel.discard_buffers();

        // before next step we wait a little
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        // absolutely bizarre websocket handshake
        let mut handshake: Option<Vec<u8>> = None;
        let mut last_received = 0usize;
        const HANDSHAKE_ATTEMPTS: usize = 3;

        for attempt in 1..=HANDSHAKE_ATTEMPTS {
            let hello = "GET /index.html\r\nHTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: 123abc\r\n\r\n"; //yes this is real
            let _ = channel.discard_buffers();
            channel
                .write_all(hello.as_bytes())
                .await
                .map_err(|e| LoupedeckError::Serial(format!("Failed to send handshake: {}", e)))?;
            info!(
                "Sent handshake to Loupedeck (attempt {}/{})",
                attempt, HANDSHAKE_ATTEMPTS
            );

            let mut buf = Vec::new();
            let started = std::time::Instant::now();
            let deadline = std::time::Duration::from_secs(4);

            while buf.len() < 128 && started.elapsed() <= deadline {
                let mut read_buf = [0u8; 256];
                let result = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    channel.read(&mut read_buf),
                )
                .await;

                match result {
                    Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&read_buf[..n]),
                    Ok(Ok(_)) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                    Ok(Err(e)) => {
                        return Err(LoupedeckError::Serial(format!(
                            "Handshake read error: {}",
                            e
                        )));
                    }
                    Err(_) => {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                }
            }

            last_received = buf.len();
            if buf.len() >= 128 {
                handshake = Some(buf);
                break;
            }

            warn!(
                "Handshake attempt {}/{} timed out after {:?}, received {} bytes; retrying",
                attempt,
                HANDSHAKE_ATTEMPTS,
                deadline,
                buf.len()
            );

            // ressetting serial state after failure
            let _ = channel.set_dtr(false);
            let _ = channel.set_rts(false);
            let _ = channel.discard_buffers();
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let _ = channel.set_dtr(true);
            let _ = channel.set_rts(true);
            let _ = channel.discard_buffers();
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }

        let mut handshake = handshake.ok_or_else(|| {
            LoupedeckError::Serial(format!(
                "Handshake read error: timed out after {} attempts, last received {} bytes",
                HANDSHAKE_ATTEMPTS, last_received
            ))
        })?;

        let remaining = handshake.split_off(128);

        if std::str::from_utf8(&handshake).is_err() {
            return Err(LoupedeckError::InvalidHandshake);
        }

        info!(
            "Handshake complete, received initial 128-byte response, {} extra bytes discarded",
            remaining.len()
        );

        let (draw_tx, draw_rx) = mpsc::unbounded_channel::<DrawCommand>();
        let (event_tx, event_rx) = mpsc::unbounded_channel::<LoupedeckEvent>();

        let inner = Arc::new(LoupedeckDeviceInner {
            channel: tokio::sync::Mutex::new(Some(channel.clone())),
            packet_id: Arc::new(AtomicU8::new(1)),
            draw_tx: draw_tx.clone(),
            event_rx: tokio::sync::Mutex::new(event_rx),
            connected: AtomicBool::new(true),
            reader_handle: tokio::sync::Mutex::new(None),
            draw_handle: tokio::sync::Mutex::new(None),
        });

        let device = LoupedeckDevice {
            port,
            inner: inner.clone(),
        };

        // spawn the reader task.
        let reader_handle = {
            let channel = channel.clone();
            tokio::spawn(async move { LoupedeckDevice::reader_loop(channel, event_tx).await })
        };

        // spawn the draw consumer task.
        let draw_handle = {
            let channel = channel.clone();
            let packet_id = inner.packet_id.clone();
            tokio::spawn(async move {
                LoupedeckDevice::draw_consumer_loop(channel, packet_id, draw_rx).await
            })
        };

        *inner.reader_handle.lock().await = Some(reader_handle);
        *inner.draw_handle.lock().await = Some(draw_handle);

        Ok(device)
    }

    /// send a shutdown signal and close the connection.
    pub async fn shutdown(&self) -> Result<(), LoupedeckError> {
        info!("Shutting down Loupedeck device on {}", self.port);
        self.inner.connected.store(false, Ordering::SeqCst);

        {
            let mut rh = self.inner.reader_handle.lock().await;
            if let Some(handle) = rh.take() {
                handle.abort();
            }
        }
        {
            let mut dh = self.inner.draw_handle.lock().await;
            if let Some(handle) = dh.take() {
                handle.abort();
            }
        }

        let mut ch = self.inner.channel.lock().await;
        if let Some(_channel) = ch.take() {
            // we are closed!
        }

        Ok(())
    }

    /// Set device brightness (0-100).
    pub async fn set_brightness(&self, brightness: u8) -> Result<(), LoupedeckError> {
        debug!("Setting brightness to {}", brightness);
        let payload = vec![brightness];
        let packet = Self::construct_ld_packet(&self.inner.packet_id, 17, &payload);

        //TODO: brightness max is 255 or 100? also, add check for < 100

        let ch = {
            let guard = self.inner.channel.lock().await;
            guard.clone()
        };

        if let Some(ref channel) = ch {
            channel.write_all(&packet).await.map_err(|e| {
                LoupedeckError::Serial(format!("Failed to write brightness: {}", e))
            })?;
        }
        Ok(())
    }

    /// Draw an image buffer at the specified position.
    pub async fn draw_buffer(
        &self,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        image: DynamicImage,
    ) -> Result<(), LoupedeckError> {
        let bgr565_data = Self::image_to_bgr565(&image);

        let cmd = DrawCommand {
            x,
            y,
            width,
            height,
            data: bgr565_data,
        };

        self.inner
            .draw_tx
            .send(cmd)
            .map_err(|_| LoupedeckError::ChannelClosed)?;
        Ok(())
    }

    /// Wipe screen
    pub async fn clear_screen(&self) -> Result<(), LoupedeckError> {
        use crate::layout::clear_regions;

        info!("Clearing Loupedeck Live display as 6 full-height regions");

        //to avoid sending 1 big packet it's borken like this
        for (x, y, w, h) in clear_regions() {
            let black = RgbImage::from_fn(w as u32, h as u32, |_, _| Rgb([0, 0, 0]));
            self.draw_buffer(x, y, w, h, DynamicImage::ImageRgb8(black))
                .await?;
        }

        Ok(())
    }

    /// Read the next raw event from the device.
    pub async fn read_event(&self) -> Result<Option<LoupedeckEvent>, LoupedeckError> {
        if !self.inner.connected.load(Ordering::SeqCst) {
            return Ok(None);
        }

        let mut rx = self.inner.event_rx.lock().await;

        match rx.recv().await {
            Some(event) => Ok(Some(event)),
            None => Ok(None),
        }
    }

    fn image_to_bgr565(image: &DynamicImage) -> Vec<u8> {
        let rgb_image = image.to_rgb8();
        let width = rgb_image.width();
        let height = rgb_image.height();
        let mut data = Vec::with_capacity((width * height) as usize * 2);

        for y in 0..height {
            for x in 0..width {
                let pixel = rgb_image.get_pixel(x, y);
                let r = pixel[0];
                let g = pixel[1];
                let b = pixel[2];

                let b5 = (b >> 3) & 0x1F;
                let g6 = ((g >> 2) & 0x3F) as u16;
                let r5 = (r >> 3) & 0x1F;

                // in python I used used PILs BGR;16 conversion. this is poorly implemented the very same LE BGR565
                let bgr565 = (b5 as u16) | (g6 << 5) | ((r5 as u16) << 11);

                data.push((bgr565 & 0xFF) as u8);
                data.push(((bgr565 >> 8) & 0xFF) as u8);
            }
        }

        data
    }

    /// Construct a Loupedeck packet
    fn construct_ld_packet(packet_id: &AtomicU8, task_id: u8, payload: &[u8]) -> Vec<u8> {
        //Note: this is based on python code, which I derived from loupedeck-rs, which was derived from node.js code
        // loupedeck-rs and node code are aimed at older version of Loupedeck Live, which has a different packet format
        // Since the original code for python was made about 4 years ago I fogot what the difference was
        // So potentially this needs to be updated with loupedeck-rs code for broader support

        let mut packet_id_val = packet_id.load(Ordering::Relaxed);
        if packet_id_val == 255 || packet_id_val == 0 {
            packet_id_val = 1;
        }
        packet_id_val += 1;
        packet_id.store(packet_id_val, Ordering::Relaxed);

        let mut message = Vec::new();
        message.push(0x82);

        if 81 + payload.len() < 255 {
            message.extend_from_slice(&(payload.len() as u32 + 128 + 3).to_le_bytes());
            message.push(0x00);
            message.push((payload.len() + 3) as u8);
            message.push(task_id);
            message.push(packet_id_val);
            message.extend_from_slice(payload);
        } else {
            message.push(0xFE); //going big mode
            message.extend_from_slice(&(payload.len() as u16 + 3).to_be_bytes());
            message.extend_from_slice(&0u32.to_le_bytes());
            message.push(0xFF);
            message.push(task_id);
            message.push(packet_id_val);
            message.extend_from_slice(payload);
        }

        debug!(
            "Outgoing packet: task_id={}, payload_len={}, packet={:02x?}",
            task_id,
            payload.len(),
            message
        );
        message
    }

    /// Build the draw payload with the 00 4D prefix.
    fn build_draw_payload(x: u16, y: u16, width: u16, height: u16, image_data: &[u8]) -> Vec<u8> {
        let mut payload = Vec::with_capacity(11 + image_data.len());
        payload.push(0x00);
        payload.push(0x4D);
        payload.extend_from_slice(&x.to_be_bytes());
        payload.extend_from_slice(&y.to_be_bytes());
        payload.extend_from_slice(&width.to_be_bytes());
        payload.extend_from_slice(&height.to_be_bytes());
        payload.extend_from_slice(image_data);
        payload
    }

    /// main reader loop: reads raw bytes from serial and parses Loupedeck events.
    async fn reader_loop(
        channel: Arc<SerialChannel>,
        event_tx: mpsc::UnboundedSender<LoupedeckEvent>,
    ) {
        info!("Loupedeck serial reader task started");
        let mut buffer = Vec::new();

        loop {
            let ch = channel.clone();
            let mut read_buf = [0u8; 4096];
            match ch.read(&mut read_buf).await {
                Ok(0) => {
                    warn!("Serial port returned EOF; reader loop exiting");
                    break;
                }
                Ok(n) => {
                    let bytes = &read_buf[..n];
                    if crate::events::dump_events_enabled() {
                        let hex: Vec<String> = bytes
                            .iter()
                            .take(64)
                            .map(|b| format!("{:02x}", b))
                            .collect();
                        info!("RX RAW: len={} bytes={}", bytes.len(), hex.join(" "));
                    }
                    buffer.extend_from_slice(bytes);
                    trace!(
                        "Reader received {} bytes, buffer now {} bytes",
                        bytes.len(),
                        buffer.len()
                    );
                }
                Err(e) => {
                    error!("Serial read error: {}", e);
                    break;
                }
            }

            Self::process_buffer(&mut buffer, &channel, &event_tx).await;
        }
    }

    /// Process buffered data, extracting complete Loupedeck packets.
    ///
    /// Packets looks like
    ///
    ///     0x82, frame_size, repeated_size, payload...
    ///
    /// The important detail is that "frame_size" includes the repeated size byte.
    /// Therefore the full frame length is `2 + frame_size`, and the actual
    /// payload length is `frame_size - 1`.
    ///
    /// Examples:
    ///
    ///     82 04 04 10 xx 01           -> ConfirmFrameBuffer, message 04 10 xx 01
    ///     82 05 05 00 00 07 00        -> ButtonPress,        message 05 00 00 07 00
    ///     82 05 05 01 00 03 ff        -> KnobRotate,         message 05 01 00 03 ff
    ///     82 09 09 4d 00 00 00 c7 ... -> TouchDown,          message 09 4d ...
    ///
    async fn process_buffer(
        buffer: &mut Vec<u8>,
        _channel: &SerialChannel,
        event_tx: &mpsc::UnboundedSender<LoupedeckEvent>,
    ) {
        loop {
            if buffer.is_empty() {
                break;
            }

            // Resynchronize to the next frame marker.
            if buffer[0] != 0x82 {
                let skipped = buffer[0];
                trace!("Discarding non-frame byte 0x{:02x}", skipped);
                buffer.remove(0);
                continue;
            }

            if buffer.len() < 3 {
                break;
            }

            let frame_size = buffer[1] as usize;
            let repeated_size = buffer[2] as usize;

            // device probably support big mode packets, but doesn't send them. So, this, untill not proven otherwise
            if frame_size == 0xFF || frame_size == 0xFE {
                warn!(
                    "Unsupported incoming extended frame marker 0x{:02x}; discarding marker",
                    frame_size
                );
                buffer.remove(0);
                continue;
            }

            if frame_size != repeated_size || !matches!(frame_size, 4 | 5 | 9) {
                trace!(
                    "Invalid incoming frame header: frame_size={}, repeated_size={}; resync",
                    frame_size,
                    repeated_size
                );
                buffer.remove(0);
                continue;
            }

            let total_len = 2 + frame_size;

            if buffer.len() < total_len {
                break;
            }

            // The repeated length byte at buffer[2] is also the high byte of the
            // real two-byte Loupedeck message header. Keep it in the message.
            let payload = buffer[2..total_len].to_vec();
            buffer.drain(..total_len);

            if payload.is_empty() {
                continue;
            }

            Self::parse_message(payload, event_tx).await;
        }
    }

    /// Parse a Loupedeck message and emit events.
    async fn parse_message(payload: Vec<u8>, event_tx: &mpsc::UnboundedSender<LoupedeckEvent>) {
        if let Some(event) = parse_loupedeck_packet(&payload) {
            let _ = event_tx.send(event);
        }
    }

    /// Draw command consumer loop: processes queued draw commands.
    async fn draw_consumer_loop(
        channel: Arc<SerialChannel>,
        packet_id: Arc<AtomicU8>,
        mut draw_rx: mpsc::UnboundedReceiver<DrawCommand>,
    ) {
        while let Some(cmd) = draw_rx.recv().await {
            let payload = Self::build_draw_payload(cmd.x, cmd.y, cmd.width, cmd.height, &cmd.data);
            let packet = Self::construct_ld_packet(&packet_id, 16, &payload);

            debug!(
                "Sending draw command: ({},{}) {}x{}, payload={} bytes, packet={} bytes",
                cmd.x,
                cmd.y,
                cmd.width,
                cmd.height,
                payload.len(),
                packet.len()
            );

            if let Err(e) = channel.write_all(&packet).await {
                error!("Failed to send draw command: {}", e);
                break;
            }

            trace!(
                "Draw command sent: ({},{}) {}x{}",
                cmd.x,
                cmd.y,
                cmd.width,
                cmd.height
            );
        }
    }
}

impl std::fmt::Debug for LoupedeckDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoupedeckDevice")
            .field("port", &self.port)
            .field("connected", &self.inner.connected.load(Ordering::SeqCst))
            .finish()
    }
}
