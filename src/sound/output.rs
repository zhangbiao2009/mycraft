//! 把声音送到声卡（M10）：用 cpal 打开默认的输出设备，在音频线程的回调里跑 `Mixer`。
//!
//! cpal 自己开一个音频线程。声卡的缓冲快空了，它就调用我们给的回调，要一块数据
//! （几毫秒的量）。回调要马上交出数据：晚了声卡就没东西放，喇叭里"啪"地断一下（叫 underrun 或 xrun）。
//! 所以回调里只做三件事，都不分配内存、不加锁：
//!
//! 1. 从队列里把主线程发来的话（`Command`）都取出来，交给 `Mixer`（`try_recv` 不等）；
//! 2. 一帧一帧地问 `Mixer` 要左右声道的值；
//! 3. 按设备的声道数和采样格式写进缓冲（比如 i16 的设备，把 −1..1 换算成 −32768..32767）。
//!
//! 打开设备、放声音要有声卡才能跑，这里只测"每种采样格式都有对应的 `build`"（`builder`）。
//! 用到的逻辑（`Mixer`、`channel_value`）在 mixer.rs 里测过了。

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    Device, ErrorKind, FromSample, I24, OutputCallbackInfo, SampleFormat, SizedSample, Stream,
    StreamConfig, U24,
};

use super::Sound;
use super::mixer::{Command, Mixer, channel_value};
use super::synth;

/// 主线程到音频线程的队列最多攒几句话。音频线程每几毫秒就取一次，正常时队列几乎是空的；
/// 满了说明音频线程不再取了（比如设备被拔掉），这时主线程丢掉新的声音，不等、也不越攒越多。
const QUEUE_LENGTH: usize = 64;

/// 打开的声音输出。
pub struct Output {
    /// 声卡的输出流。drop 掉它，声音就停了，所以要一直拿着。
    pub stream: Stream,
    /// 往音频线程发话的那一头。
    pub commands: SyncSender<Command>,
}

/// 打开默认的输出设备，按它的采样率合成所有声音，开始放（一开始什么也不放，只是静音的 0）。
/// 没有设备、打不开、采样格式不认识时返回原因。
pub fn open() -> Result<Output, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default output device")?;
    let supported = device
        .default_output_config()
        .map_err(|err| err.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();

    let start = Instant::now();
    // 每个声音的每个版本（脚步有 4 个，见 `synth::takes`）。
    let bank = Sound::ALL
        .iter()
        .map(|&sound| {
            (0..synth::takes(sound))
                .map(|take| synth::render(sound, take, config.sample_rate))
                .collect()
        })
        .collect();
    log::info!(
        "Sound: synthesized {} sounds in {} ms",
        Sound::ALL.len(),
        start.elapsed().as_millis()
    );

    let (commands, queue) = sync_channel(QUEUE_LENGTH);
    let mixer = Mixer::new(bank);
    let build = builder(format).ok_or_else(|| format!("unsupported sample format {format}"))?;
    let stream = build(&device, config, mixer, queue).map_err(|err| err.to_string())?;
    stream.play().map_err(|err| err.to_string())?;

    let name = device
        .id()
        .map_or_else(|_| "unknown device".to_string(), |id| id.to_string());
    log::info!(
        "Sound: {name}, {} Hz, {} channels, {format}",
        config.sample_rate,
        config.channels
    );
    Ok(Output { stream, commands })
}

/// 建输出流的函数（`build::<某个采样类型>`）。
type Builder = fn(&Device, StreamConfig, Mixer, Receiver<Command>) -> Result<Stream, cpal::Error>;

/// 设备的采样格式 → 用哪个 `build`。所有 PCM 格式（一个个采样值的格式）都有，
/// `T::from_sample` 负责把 −1..1 换算过去（比如 u8 是 0..255，中间 128 是静音）。
/// DSD（一位一位的比特流）写不进采样值，返回 `None`。
fn builder(format: SampleFormat) -> Option<Builder> {
    Some(match format {
        SampleFormat::I8 => build::<i8>,
        SampleFormat::I16 => build::<i16>,
        SampleFormat::I24 => build::<I24>,
        SampleFormat::I32 => build::<i32>,
        SampleFormat::I64 => build::<i64>,
        SampleFormat::U8 => build::<u8>,
        SampleFormat::U16 => build::<u16>,
        SampleFormat::U24 => build::<U24>,
        SampleFormat::U32 => build::<u32>,
        SampleFormat::U64 => build::<u64>,
        SampleFormat::F32 => build::<f32>,
        SampleFormat::F64 => build::<f64>,
        _ => return None,
    })
}

/// 建一个采样格式是 `T` 的输出流。`mixer` 和 `queue` 搬进回调里，从此只有音频线程碰它们。
fn build<T>(
    device: &Device,
    config: StreamConfig,
    mut mixer: Mixer,
    queue: Receiver<Command>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &OutputCallbackInfo| {
            while let Ok(command) = queue.try_recv() {
                mixer.apply(command);
            }
            for frame in data.chunks_mut(channels) {
                let (left, right) = mixer.next_frame();
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = T::from_sample(channel_value(channels, channel, left, right));
                }
            }
        },
        // 这个回调只在出错时才被调用。在 ALSA 上它和上面放声音的回调在同一个音频线程里
        // （两块数据之间），不过这时已经出错了，偶尔写一行日志没关系。
        // 偶尔断一下（xrun）很常见，只在调试日志里记。
        |err: cpal::Error| match err.kind() {
            ErrorKind::Xrun => log::debug!("Sound: {err}"),
            _ => log::warn!("Sound: stream error: {err}"),
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pcm_sample_format_has_a_builder() {
        // 不管设备要哪种 PCM 格式（整数、无符号、24 位、浮点），都换算得过去，不会因为格式没声音。
        use SampleFormat::*;
        for format in [I8, I16, I24, I32, I64, U8, U16, U24, U32, U64, F32, F64] {
            assert!(builder(format).is_some(), "{format}");
        }
        // DSD 是一位一位的比特流，不是一个个采样值，没法把 −1..1 的数写进去。
        for format in [DsdU8, DsdU16, DsdU32] {
            assert!(builder(format).is_none(), "{format}");
        }
    }
}
