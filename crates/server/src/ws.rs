//! 实时事件广播中心（WebSocket `WsEvent`）

use tieba_prime_domain::WsEvent;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct WsHub {
    sender: broadcast::Sender<WsEvent>,
}

impl Default for WsHub {
    fn default() -> Self {
        Self::new(256)
    }
}

impl WsHub {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    pub fn publish(&self, event: WsEvent) {
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<WsEvent> {
        self.sender.subscribe()
    }
}
