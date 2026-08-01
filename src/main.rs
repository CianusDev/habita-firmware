mod http_server;
mod mdns;
mod relay;
mod safety;
mod wifi;

use crate::safety::SafetyGuard;
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{delay::FreeRtos, gpio::PinDriver, peripherals::Peripherals},
    nvs::EspDefaultNvsPartition,
};
use relay::Relay;
use std::sync::{Arc, Mutex};

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;

    // let _wifi = wifi::connect(peripherals.modem, sysloop, nvs)?;
    let _wifi = wifi::start_access_point(peripherals.modem, sysloop, nvs)?;

    let pin = PinDriver::output(peripherals.pins.gpio4)?;
    let relay = Relay::new(pin);
    let guard = Arc::new(Mutex::new(SafetyGuard::new(relay)));

    // Le serveur doit rester vivant : on garde la variable.
    let _server = http_server::start(Arc::clone(&guard))?;

    // Doit rester vivant, comme le serveur.
    let _mdns = mdns::start()?;

    // Boucle principale : la sécurité tourne indépendamment du HTTP.
    loop {
        {
            // Verrou pris brièvement, puis relâché immédiatement
            // pour ne pas bloquer les requêtes HTTP entrantes.
            let mut g = guard
                .lock()
                .map_err(|_| anyhow::anyhow!("verrou empoisonné"))?;
            g.check()?;
        }
        FreeRtos::delay_ms(1000);
    }

    // loop {
    //     log::info!("Relais : ON");
    //     led.set_high()?;
    //     guard.request_on()?;
    //     FreeRtos::delay_ms(4000);

    //     log::info!("Relais : OFF");
    //     led.set_low()?;
    //     guard.request_off()?;
    //     FreeRtos::delay_ms(4000);
    //     guard.check()?;
    // }
}
