//! Núcleo do Luma: protocolo local Tuya, API do app Positivo e descoberta na rede.
//! Não depende de interface — dá para testar no Linux contra uma lâmpada simulada.

pub mod cloud;
pub mod codec;
pub mod discover;
pub mod schedule;
pub mod tuya;
