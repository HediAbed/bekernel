mod device;

pub use device::SoundHostDevice;
pub use host_core::{SAMPLES_PER_FRAME, SOUND_RING_RATE_HZ, SoundReader, SoundWriter, sound_ring};
