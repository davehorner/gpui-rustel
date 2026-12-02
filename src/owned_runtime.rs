use rustel_ui_adapter::{Config, Output, ScoreValidator};
use std::{io, sync::mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostMode { Process, Embedded }

pub(crate) enum OwnedRuntime {
    Process(rustel_ui_adapter::Hosted),
    Embedded(crate::embedded_runtime::Hosted),
}
impl OwnedRuntime {
    pub fn spawn(config: Config, mode: HostMode) -> io::Result<Self> {
        match mode {
            HostMode::Process => rustel_ui_adapter::Hosted::spawn(config).map(Self::Process),
            HostMode::Embedded => crate::embedded_runtime::Hosted::spawn(config).map(Self::Embedded),
        }
    }
    pub fn events(&self) -> &mpsc::Receiver<Output> {
        match self { Self::Process(host) => &host.events, Self::Embedded(host) => &host.events }
    }
    pub fn send(&self, command: music_link::Command) -> Result<(), String> {
        match self { Self::Process(host) => host.send(command), Self::Embedded(host) => host.send(command) }
    }
    pub fn restart(&self) -> Result<(), String> {
        match self { Self::Process(host) => host.restart(), Self::Embedded(host) => host.restart() }
    }
    pub fn validator(&self) -> ScoreValidator {
        match self { Self::Process(host) => host.validator(), Self::Embedded(host) => host.validator() }
    }
    pub fn is_healthy(&self) -> bool {
        match self { Self::Process(_) => true, Self::Embedded(host) => host.is_healthy() }
    }
}
