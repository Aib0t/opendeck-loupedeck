use data_url::DataUrl;
use image::{imageops::FilterType, load_from_memory, DynamicImage};
use log::{debug, error, info, warn};
use openaction::{SetImageEvent, OUTBOUND_EVENT_MANAGER};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::LazyLock,
};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::{
    events::{event_to_opendeck, log_event, OpenDeckEvent},
    layout::{
        opendeck_position_to_rect, rect_to_pixels, Rect, DISPLAY_COLS, DISPLAY_KEY_COUNT,
        ENCODER_COUNT, STRIP_WIDTH, TILE_HEIGHT, TILE_WIDTH, TOTAL_COLS, TOTAL_ROWS,
    },
    loupedeck_transport::{LoupedeckDevice, LoupedeckError},
    mappings::CandidateDevice,
    DEVICES, TOKENS,
};

static IMAGE_CACHE: LazyLock<Mutex<std::collections::HashMap<(String, usize), u64>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn hash_image_payload(position: usize, image_data: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    position.hash(&mut hasher);
    image_data.hash(&mut hasher);
    hasher.finish()
}

fn is_strip_rect(rect: Rect) -> bool {
    rect.col == 0 || rect.col == DISPLAY_COLS - 1
}

fn resize_image(image: &DynamicImage, width: u16, height: u16) -> DynamicImage {
    image.resize_exact(width as u32, height as u32, FilterType::Lanczos3)
}

fn crop_image_to_strip(image: DynamicImage) -> DynamicImage {
    image.crop_imm(
        ((TILE_WIDTH - STRIP_WIDTH) / 2) as u32,
        0,
        STRIP_WIDTH as u32,
        TILE_HEIGHT as u32,
    )
}

/// Initializes a Loupedeck device and starts the event forwarding loop.
pub async fn device_task(candidate: CandidateDevice, token: CancellationToken) {
    info!("Starting device task for {}", candidate.id);

    let device = async {
        let device = LoupedeckDevice::connect(&candidate.port_name).await?;

        // Start from a predictable state before OpenDeck begins sending images.
        device.set_brightness(80).await.ok();
        device.clear_screen().await.ok();

        Ok::<LoupedeckDevice, LoupedeckError>(device)
    }
    .await;

    let device = match device {
        Ok(d) => d,
        Err(e) => {
            handle_error(&candidate.id, &format!("{}", e)).await;
            error!("Failed to connect to Loupedeck {}: {}", candidate.id, e);

            // The watcher marks devices as pending by inserting a token before
            // device_task starts. If connect() fails before the device is inserted
            // into DEVICES, the normal shutdown cleanup path is not reached.
            // Remove the token here so the watcher can retry later, while still
            // avoiding duplicate concurrent connect attempts.
            TOKENS.write().await.remove(&candidate.id);
            return;
        }
    };

    info!("Registering Loupedeck device {}", candidate.id);

    if let Some(outbound) = OUTBOUND_EVENT_MANAGER.lock().await.as_mut() {
        if let Err(e) = outbound
            .register_device(
                candidate.id.clone(),
                "Loupedeck Live".to_string(),
                TOTAL_ROWS as u8,
                TOTAL_COLS as u8,
                ENCODER_COUNT as u8,
                0,
            )
            .await
        {
            error!("Failed to register device {}: {}", candidate.id, e);
            return;
        }
    }

    DEVICES
        .write()
        .await
        .insert(candidate.id.clone(), device.clone());

    info!("Device {} registered and ready", candidate.id);

    device_events_task(&candidate, token.clone()).await;

    info!("Shutting down device {}", candidate.id);

    if let Some(outbound) = OUTBOUND_EVENT_MANAGER.lock().await.as_mut() {
        if let Err(e) = outbound.deregister_device(candidate.id.clone()).await {
            error!("Failed to deregister device {}: {}", candidate.id, e);
        }
    }

    DEVICES.write().await.remove(&candidate.id);
    TOKENS.write().await.remove(&candidate.id);

    if let Err(e) = device.shutdown().await {
        warn!("Error shutting down device {}: {}", candidate.id, e);
    }

    info!("Device task finished for {}", candidate.id);
}

/// Handles errors from device operations.
/// Returns true if the error is non-fatal and we should continue.
pub async fn handle_error(id: &str, error_msg: &str) -> bool {
    error!("Device {} error: {}", id, error_msg);

    // Non-fatal errors: image conversion issues, etc.
    if error_msg.contains("Image") || error_msg.contains("InvalidPacket") {
        return true;
    }

    // Fatal errors: deregister and clean up
    info!("Deregistering device {}", id);
    if let Some(outbound) = OUTBOUND_EVENT_MANAGER.lock().await.as_mut() {
        let _ = outbound.deregister_device(id.to_string()).await;
    }

    info!("Cancelling tasks for device {}", id);
    if let Some(token) = TOKENS.read().await.get(id) {
        token.cancel();
    }

    info!("Removing device {} from registry", id);
    DEVICES.write().await.remove(id);
    TOKENS.write().await.remove(id);

    false
}

/// Main event loop
async fn device_events_task(candidate: &CandidateDevice, token: CancellationToken) {
    info!("Starting event loop for {}", candidate.id);

    let devices = DEVICES.read().await;
    let device = match devices.get(&candidate.id) {
        Some(d) => d.clone(),
        None => {
            error!("Device {} not found in registry", candidate.id);
            return;
        }
    };
    drop(devices);

    loop {
        tokio::select! {
            _ = token.cancelled() => {
                info!("Device event loop for {} cancelled", candidate.id);
                break;
            }

            result = device.read_event() => {
                match result {
                    Ok(Some(raw_event)) => {
                        log_event(&raw_event);

                        let opendeck_events = event_to_opendeck(&raw_event);

                        let mut outbound_guard = OUTBOUND_EVENT_MANAGER.lock().await;
                        let Some(outbound) = outbound_guard.as_mut() else {
                            warn!("Outbound event manager unavailable");
                            continue;
                        };

                        for event in opendeck_events {
                            let dev_id = candidate.id.clone();

                            match event {
                                OpenDeckEvent::KeyDown(pos) => {
                                    if let Err(e) = outbound.key_down(dev_id, pos as u8).await {
                                        error!("Failed to send key_down: {}", e);
                                    }
                                }
                                OpenDeckEvent::KeyUp(pos) => {
                                    if let Err(e) = outbound.key_up(dev_id, pos as u8).await {
                                        error!("Failed to send key_up: {}", e);
                                    }
                                }
                                OpenDeckEvent::EncoderDown(pos) => {
                                    if let Err(e) = outbound.encoder_down(dev_id, pos as u8).await {
                                        error!("Failed to send encoder_down: {}", e);
                                    }
                                }
                                OpenDeckEvent::EncoderUp(pos) => {
                                    if let Err(e) = outbound.encoder_up(dev_id, pos as u8).await {
                                        error!("Failed to send encoder_up: {}", e);
                                    }
                                }
                                OpenDeckEvent::EncoderChange(pos, delta) => {
                                    if let Err(e) = outbound.encoder_change(dev_id, pos as u8, delta).await {
                                        error!("Failed to send encoder_change: {}", e);
                                    }
                                }
                            }
                        }
                    }

                    Ok(None) => {
                        info!(
                            "Device {} event channel closed; treating as disconnect",
                            candidate.id
                        );
                        break;
                    }

                    Err(e) => {
                        error!("Error reading events from {}: {}", candidate.id, e);

                        if !handle_error(&candidate.id, &format!("{}", e)).await {
                            break;
                        }
                    }
                }
            }
        }
    }

    info!("Event loop finished for {}", candidate.id);
}

/// Handles SetImage events from OpenDeck.
///
/// OpenDeck sends images as data URLs. This function parses the data URL,
/// converts the image, and sends it to the Loupedeck display.
pub async fn handle_set_image(
    device: &LoupedeckDevice,
    event: SetImageEvent,
) -> Result<(), String> {
    debug!("SetImage event: {:#?}", event);

    // Only the 18 display positions are drawable.the rest is not
    if let Some(controller) = event.controller.as_deref() {
        if controller.eq_ignore_ascii_case("Encoder")
            || controller.eq_ignore_ascii_case("Knob")
            || controller.eq_ignore_ascii_case("Button")
        {
            debug!("Skipping non-display image for controller {}", controller);
            return Ok(());
        }
    }

    match (event.position, event.image) {
        (Some(position), Some(image_data)) => {
            let position = position as usize;

            if position >= DISPLAY_KEY_COUNT {
                debug!(
                    "Skipping image for non-display position {}", //Starting from 0, not 1
                    position,
                    //DISPLAY_KEY_COUNT - 1
                );
                return Ok(());
            }

            let cache_key = (event.device.clone(), position);
            let payload_hash = hash_image_payload(position, image_data.as_str());
            {
                let mut cache = IMAGE_CACHE.lock().await;
                if cache.get(&cache_key).copied() == Some(payload_hash) {
                    debug!("Skipping unchanged image for display position {}", position);
                    return Ok(());
                }
                cache.insert(cache_key, payload_hash);
            }

            debug!("Setting image for display position {}", position);

            let url = DataUrl::process(image_data.as_str())
                .map_err(|e| format!("Failed to parse data URL: {}", e))?;

            let (body, _fragment) = url
                .decode_to_vec()
                .map_err(|e| format!("Failed to decode data URL: {}", e))?;

            // let image_format =
            //     if url.mime_type().subtype == "jpeg" || url.mime_type().subtype == "jpg" {
            //         image::ImageFormat::Jpeg
            //     } else if url.mime_type().subtype == "bmp" {
            //         image::ImageFormat::Bmp
            //     } else if url.mime_type().subtype == "png" {
            //         image::ImageFormat::Png
            //     } else {
            //         warn!("Unsupported image MIME type: {}, skipping", url.mime_type());
            //         return Ok(());
            //     };

            // let image = load_from_memory_with_format(&body, image_format)
            //     .map_err(|e| format!("Failed to load image: {}", e))?;

            // ^ technically safer, but eh
            let image =
                load_from_memory(&body).map_err(|e| format!("Failed to load image: {}", e))?;

            if let Some(rect) = opendeck_position_to_rect(position) {
                let (x, y, w, h) = rect_to_pixels(rect);
                let image = if is_strip_rect(rect) {
                    let image = resize_image(&image, TILE_WIDTH, TILE_HEIGHT);
                    crop_image_to_strip(image)
                } else {
                    resize_image(&image, w, h)
                };
                debug!(
                    "Drawing display position {} at x={}, y={}, w={}, h={}",
                    position, x, y, w, h
                );

                device
                    .draw_buffer(x, y, w, h, image)
                    .await
                    .map_err(|e| format!("Failed to draw image: {}", e))?;
            }
        }
        (Some(position), None) => {
            let position = position as usize;

            if position >= DISPLAY_KEY_COUNT {
                debug!("Skipping clear for non-display position {}", position);
                return Ok(());
            }

            let cache_key = (event.device.clone(), position);
            {
                let mut cache = IMAGE_CACHE.lock().await;
                if cache.get(&cache_key).copied() == Some(0) {
                    debug!("Skipping unchanged clear for display position {}", position);
                    return Ok(());
                }
                cache.insert(cache_key, 0);
            }

            debug!("Clearing display position {}", position);

            if let Some(rect) = opendeck_position_to_rect(position) {
                let (x, y, w, h) = rect_to_pixels(rect);
                let black =
                    image::RgbImage::from_fn(w as u32, h as u32, |_, _| image::Rgb([0, 0, 0]));
                device
                    .draw_buffer(x, y, w, h, image::DynamicImage::ImageRgb8(black))
                    .await
                    .map_err(|e| format!("Failed to clear display image: {}", e))?;
            }
        }
        (None, None) => {
            {
                let mut cache = IMAGE_CACHE.lock().await;
                cache.retain(|(device_id, _), _| device_id != &event.device);
            }

            info!("Clearing all display images");
            device
                .clear_screen()
                .await
                .map_err(|e| format!("Failed to clear screen: {}", e))?;
        }
        _ => {
            debug!("SetImage event with image but no position, or position but no image action");
        }
    }

    Ok(())
}
