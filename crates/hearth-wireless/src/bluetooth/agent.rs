//! The pairing agent: `org.bluez.Agent1`, which BlueZ calls with its questions.

use async_channel::Sender;
use zbus::OwnedObjectPath;

pub const PATH: &str = "/org/hearth/BluetoothAgent";

/// For the devices that predate Secure Simple Pairing and have a fixed code.
const PIN_CODE: &str = "0000";

/// A call of BlueZ that the state answers.
#[derive(Debug)]
pub enum AgentCall {
    Ask {
        device: OwnedObjectPath,
        question: Question,
        /// Accepts or refuses; dropped, the question is cancelled.
        reply: Sender<bool>,
    },
    /// BlueZ no longer waits for the answer to its last question.
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// Whether the device shows this passkey.
    Confirm(u32),
    /// The code to type on the device.
    Show(String),
    /// Whether a device that predates Secure Simple Pairing may be given the usual code.
    PinCode,
    /// Whether a device may pair by itself.
    Pairing,
    /// Whether a device may use a service of the console.
    Service,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

/// A passkey as devices show it.
pub fn digits(passkey: u32) -> String {
    format!("{passkey:06}")
}

pub struct Agent {
    calls: Sender<AgentCall>,
}

impl Agent {
    pub fn new(calls: Sender<AgentCall>) -> Agent {
        Agent { calls }
    }

    async fn ask(&self, device: OwnedObjectPath, question: Question) -> Result<(), Refusal> {
        let (reply, answer) = async_channel::bounded(1);
        let ask = AgentCall::Ask {
            device,
            question,
            reply,
        };
        // Without a reader, the reply is dropped with the call.
        let _ = self.calls.try_send(ask);
        match answer.recv().await {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::Rejected("refused".to_owned())),
            Err(_) => Err(Refusal::Canceled("no answer".to_owned())),
        }
    }

    fn withdraw(&self) {
        let _ = self.calls.try_send(AgentCall::Cancel);
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        self.withdraw();
    }

    async fn request_pin_code(&self, device: OwnedObjectPath) -> Result<&str, Refusal> {
        self.ask(device, Question::PinCode).await?;
        Ok(PIN_CODE)
    }

    async fn display_pin_code(
        &self,
        device: OwnedObjectPath,
        pincode: String,
    ) -> Result<(), Refusal> {
        self.ask(device, Question::Show(pincode)).await
    }

    /// Never called for an agent that has no keyboard.
    fn request_passkey(&self, _device: OwnedObjectPath) -> Result<u32, Refusal> {
        Err(Refusal::Rejected("no keyboard".to_owned()))
    }

    async fn display_passkey(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
        _entered: u16,
    ) -> Result<(), Refusal> {
        self.ask(device, Question::Show(digits(passkey))).await
    }

    async fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
    ) -> Result<(), Refusal> {
        self.ask(device, Question::Confirm(passkey)).await
    }

    async fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), Refusal> {
        self.ask(device, Question::Pairing).await
    }

    async fn authorize_service(
        &self,
        device: OwnedObjectPath,
        _uuid: String,
    ) -> Result<(), Refusal> {
        self.ask(device, Question::Service).await
    }

    fn cancel(&self) {
        self.withdraw();
    }
}
