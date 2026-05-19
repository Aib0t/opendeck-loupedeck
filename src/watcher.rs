//! Device watcher for Loupedeck serial port discovery and lifecycle management.

use crate::{
    device::device_task,
    mappings::{
        find_loupedeck_ports, get_loupedeck_port, sanitize_port_for_id, CandidateDevice,
        DEVICE_NAME, DEVICE_NAMESPACE,
    },
    DEVICES, TOKENS, TRACKER,
};
use log::{debug, error, info};
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;

const INITIAL_SCAN_DELAY: Duration = Duration::from_secs(2);

const RESCAN_DELAY: Duration = Duration::from_secs(3); // lower to 5?

// Limiting D E T E R M I N A T I O N
const MAX_BACKOFF: Duration = Duration::from_secs(10);

/// Main watcher task
pub async fn watcher_task(token: CancellationToken) {
    let tracker = TRACKER.lock().await.clone();

    // Check for explicit port override
    if let Some(port) = get_loupedeck_port() {
        info!("LOUPEDECK_PORT set to {}, using single port mode", port);
        let safe_port_id = sanitize_port_for_id(&port);

        let candidate = CandidateDevice {
            id: format!("{}-{}-{}", DEVICE_NAMESPACE, DEVICE_NAME, safe_port_id),
            port_name: port,
        };
        spawn_device(tracker.clone(), candidate).await;

        token.cancelled().await;
        info!("Watcher task cancelled");
        return;
    }

    // eppy
    sleep(INITIAL_SCAN_DELAY).await;

    loop {
        info!("Scanning for Loupedeck devices...");

        match find_loupedeck_ports().await {
            Ok(candidates) => {
                info!("Found {} candidate Loupedeck device(s)", candidates.len());

                for candidate in candidates {
                    debug!("Candidate device: {:?}", candidate.id);

                    // Check if already connected or already being connected.
                    if DEVICES.read().await.contains_key(&candidate.id) {
                        debug!("Device {} already connected, skipping", candidate.id);
                        continue;
                    }

                    if TOKENS.read().await.contains_key(&candidate.id) {
                        debug!(
                            "Device {} already has an active/pending task, skipping",
                            candidate.id
                        );
                        continue;
                    }

                    info!("Connecting to new Loupedeck device: {}", candidate.id);
                    spawn_device(tracker.clone(), candidate).await;
                }
            }
            Err(e) => {
                error!("Error scanning for devices: {}", e);
            }
        }

        // Wait before next scan, or until cancelled
        let delay = std::cmp::min(RESCAN_DELAY, MAX_BACKOFF);
        tokio::select! {
            _ = sleep(delay) => {},
            _ = token.cancelled() => {
                info!("Watcher task cancelled");
                break;
            }
        }
    }
}

/// Spawn a device task for a candidate, with cancellation safety.
async fn spawn_device(tracker: tokio_util::task::TaskTracker, candidate: CandidateDevice) {
    let mut tokens = TOKENS.write().await;
    if tokens.contains_key(&candidate.id) {
        debug!(
            "Device {} already has a token; not spawning duplicate task",
            candidate.id
        );
        return;
    }

    let device_token = CancellationToken::new();
    tokens.insert(candidate.id.clone(), device_token.clone());
    drop(tokens);

    tracker.spawn(device_task(candidate, device_token));
}
