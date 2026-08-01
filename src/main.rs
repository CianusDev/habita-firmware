mod relay;
mod safety;
use esp_idf_svc::hal::{delay::FreeRtos, gpio::PinDriver, peripherals::Peripherals};
use relay::Relay;

use crate::safety::SafetyGuard;

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;
    let mut led = PinDriver::output(peripherals.pins.gpio2)?;
    let pin = PinDriver::output(peripherals.pins.gpio4)?;
    let relay = Relay::new(pin);
    let mut guard = SafetyGuard::new(relay);

    loop {
        log::info!("Relais : ON");
        led.set_high()?;
        guard.request_on()?;
        FreeRtos::delay_ms(4000);

        log::info!("Relais : OFF");
        led.set_low()?;
        guard.request_off()?;
        FreeRtos::delay_ms(4000);
        guard.check()?;
    }
}
