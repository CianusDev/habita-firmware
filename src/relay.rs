use anyhow::Result;
use esp_idf_svc::hal::gpio::{Output, PinDriver};

/// Représente un relais piloté par une broche GPIO.
/// Encapsule la logique "active-low" pour que le reste du code
/// n'ait jamais à s'en soucier.
pub struct Relay<'a> {
    pin: PinDriver<'a, Output>,
}

impl<'a> Relay<'a> {
    pub fn new(pin: PinDriver<'a, Output>) -> Self {
        Self { pin }
    }

    /// Active le relais (ferme le contact).
    pub fn on(&mut self) -> Result<()> {
        self.pin.set_high()?; // logique inversée : HIGH = actif sur ce module
        Ok(())
    }

    /// Désactive le relais (ouvre le contact).
    pub fn off(&mut self) -> Result<()> {
        self.pin.set_low()?; // logique inversée : LOW = actif sur ce module
        Ok(())
    }
}
