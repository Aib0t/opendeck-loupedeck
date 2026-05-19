use device::handle_set_image;
use log::{debug, error, info};
use openaction::{
    init_plugin, EventHandlerResult, OutboundEventManager, SetBrightnessEvent, SetImageEvent,
};
use std::{collections::HashMap, process::exit, sync::LazyLock};
use tokio::sync::{Mutex, RwLock};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use watcher::watcher_task;

#[cfg(not(target_os = "windows"))]
use tokio::signal::unix::{signal, SignalKind};

mod device;
mod events;
mod layout;
mod loupedeck_transport;
mod mappings;
mod watcher;

pub static DEVICES: LazyLock<RwLock<HashMap<String, loupedeck_transport::LoupedeckDevice>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
pub static TOKENS: LazyLock<RwLock<HashMap<String, CancellationToken>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
pub static TRACKER: LazyLock<Mutex<TaskTracker>> = LazyLock::new(|| Mutex::new(TaskTracker::new()));

struct LoupedeckGlobalHandler {}

impl openaction::GlobalEventHandler for LoupedeckGlobalHandler {
    async fn plugin_ready(
        &self,
        _outbound: &mut openaction::OutboundEventManager,
    ) -> EventHandlerResult {
        info!("Plugin ready, starting device watcher");
        let tracker = TRACKER.lock().await.clone();

        let token = CancellationToken::new();
        tracker.spawn(watcher_task(token.clone()));

        TOKENS
            .write()
            .await
            .insert("_watcher_task".to_string(), token);

        info!("Loupedeck OpenDeck plugin initialized");

        Ok(())
    }

    async fn set_image(
        &self,
        event: SetImageEvent,
        _outbound: &mut OutboundEventManager,
    ) -> EventHandlerResult {
        debug!("SetImage event: {:#?}", event);

        if event.controller == Some("Encoder".to_string()) {
            debug!("Skipping encoder image");
            return Ok(());
        }

        let id = event.device.clone();

        if let Some(device) = DEVICES.read().await.get(&event.device) {
            handle_set_image(device, event)
                .await
                .map_err(|err| {
                    error!("Error handling set_image for {}: {}", id, err);
                })
                .ok();
        } else {
            error!("Received set_image for unknown device: {}", event.device);
        }

        Ok(())
    }

    async fn set_brightness(
        &self,
        event: SetBrightnessEvent,
        _outbound: &mut OutboundEventManager,
    ) -> EventHandlerResult {
        debug!("SetBrightness event: {:#?}", event);

        let id = event.device.clone();

        if let Some(device) = DEVICES.read().await.get(&event.device) {
            if let Err(e) = device.set_brightness(event.brightness).await {
                error!("Failed to set brightness for {}: {}", id, e);
            }
        } else {
            error!(
                "Received set_brightness for unknown device: {}",
                event.device
            );
        }

        Ok(())
    }
}

struct LoupedeckActionHandler {}

impl openaction::ActionEventHandler for LoupedeckActionHandler {}

async fn shutdown() {
    let tokens = TOKENS.write().await;

    for (_, token) in tokens.iter() {
        token.cancel();
    }
}

async fn connect() {
    if let Err(error) = init_plugin(LoupedeckGlobalHandler {}, LoupedeckActionHandler {}).await {
        error!("Failed to initialize OpenDeck plugin: {}", error);
        exit(1);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn sigterm() -> Result<(), Box<dyn std::error::Error>> {
    let mut sig = signal(SignalKind::terminate())?;
    sig.recv().await;
    Ok(())
}

#[cfg(target_os = "windows")]
async fn sigterm() -> Result<(), Box<dyn std::error::Error>> {
    // Windows termination handling - pending proper implementation
    std::future::pending::<()>().await;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    simplelog::TermLogger::init(
        simplelog::LevelFilter::Info,
        simplelog::Config::default(),
        simplelog::TerminalMode::Stdout,
        simplelog::ColorChoice::Never,
    )
    .unwrap();

    info!("Loupedeck OpenDeck Plugin starting");

    tokio::select! {
        _ = connect() => {},
        _ = sigterm() => {},
    }

    info!("Shutting down");

    shutdown().await;

    let tracker = TRACKER.lock().await.clone();

    info!("Waiting for tasks to finish");

    tracker.close();
    tracker.wait().await;

    info!("All tasks finished, exiting");

    Ok(())
}
