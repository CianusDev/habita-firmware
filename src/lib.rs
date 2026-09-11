pub mod channels;
pub mod circuits;
mod device;
mod dht22;
pub mod http_server;
mod ldr;
pub mod mdns;
pub mod relay;
pub mod safety;
pub mod sensors;
pub mod storage;
pub mod wifi;

// --- Brochage ---------------------------------------------------------------
//
// Ces constantes décrivent les capteurs câblés. Les broches des relais sont
// assemblées dans main.rs, au moment où les périphériques ESP32 sont distribués.

/// Capteur DHT22 — température et humidité ambiantes.
pub const GPIO_DHT22: u8 = 23;

/// Photorésistance — luminosité relative. Broche d'entrée seule, sur ADC1.
pub const GPIO_LDR: u8 = 34;
