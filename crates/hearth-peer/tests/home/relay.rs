//! A stretch of network that can hold what goes through it.

use std::net::SocketAddr;

use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Passes on what comes to its address to one device, and the answers back. After a number of
/// bytes of answers, it holds the rest until it is told to go on.
pub struct Relay {
    pub address: SocketAddr,
    is_open: watch::Sender<bool>,
    is_holding: watch::Receiver<bool>,
    task: JoinHandle<()>,
}

impl Relay {
    pub async fn before(target: SocketAddr, allowance: usize) -> std::io::Result<Self> {
        let near = UdpSocket::bind("127.0.0.1:0").await?;
        let far = UdpSocket::bind("127.0.0.1:0").await?;
        far.connect(target).await?;
        let address = near.local_addr()?;
        let (is_open, opened) = watch::channel(false);
        let (hold, is_holding) = watch::channel(false);
        let task = tokio::spawn(pass(near, far, allowance, opened, hold));
        Ok(Self {
            address,
            is_open,
            is_holding,
            task,
        })
    }

    /// Waits until it holds what comes.
    pub async fn holds(&self) -> Result<(), watch::error::RecvError> {
        self.is_holding.clone().wait_for(|holds| *holds).await?;
        Ok(())
    }

    /// Lets everything through from now on.
    pub fn go_on(&self) {
        self.is_open.send_replace(true);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn pass(
    near: UdpSocket,
    far: UdpSocket,
    allowance: usize,
    mut opened: watch::Receiver<bool>,
    hold: watch::Sender<bool>,
) {
    let (mut from_near, mut from_far) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    let (mut caller, mut passed) = (None, 0);
    loop {
        let holds = passed >= allowance && !*opened.borrow_and_update();
        hold.send_replace(holds);
        // An error is that of a device that is off: its packets are lost like any other.
        tokio::select! {
            received = near.recv_from(&mut from_near) => {
                if let Ok((size, from)) = received {
                    caller = Some(from);
                    let _lost = far.send(&from_near[..size]).await;
                }
            }
            received = far.recv(&mut from_far), if !holds => {
                if let (Ok(size), Some(caller)) = (received, caller) {
                    passed += size;
                    let _lost = near.send_to(&from_far[..size], caller).await;
                }
            }
            Ok(()) = opened.changed() => {}
        }
    }
}
