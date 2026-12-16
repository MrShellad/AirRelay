//! Windows Media Foundation H.264 Annex-B decoder implementing `relay_core::video::VideoDecoder`.
//!
//! Supports **true GPU hardware decoding** (NVIDIA NVDEC / Intel QuickSync / AMD AMF) by binding a
//! user-selected or auto-selected DXGI `ID3D11Device` via `IMFDXGIDeviceManager` +
//! `MFT_MESSAGE_SET_D3D_MANAGER` to Windows' built-in `CLSID_MSH264DecoderMFT`, with automatic
//! fallback to Media Foundation CPU decoding when `"software"` is requested or D3D11 video
//! acceleration is unavailable.

#![allow(
    unsafe_code,
    reason = "Windows Media Foundation and D3D11/DXGI COM FFI boundary"
)]

use std::{mem::ManuallyDrop, ptr};

use relay_core::video::{DecodedBgraFrame, VideoAdapterInfo, VideoDecodeError, VideoDecoder};
use windows::{
    Win32::{
        Foundation::{E_NOINTERFACE, HMODULE, RPC_E_CHANGED_MODE},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1},
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
            },
            Dxgi::{
                CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIAdapter1,
                IDXGIFactory1,
            },
        },
        Media::MediaFoundation::{
            IMF2DBuffer, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType,
            IMFSample, IMFTransform, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
            MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
            MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_VERSION, MFCreateDXGIDeviceManager,
            MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video,
            MFSTARTUP_NOSOCKET, MFShutdown, MFStartup, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
            MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER,
            MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFVideoArea,
            MFVideoFormat_H264, MFVideoFormat_NV12,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
    },
    core::{GUID, Interface},
};

/// Well-known CLSID of the built-in Microsoft H.264 Video Decoder MFT (`msmpeg2vdec.dll`).
const CLSID_MSH264_DECODER_MFT: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);
/// Standard CodecAPI attribute enabling zero-reordering low-latency decoding.
const CODECAPI_AV_LOW_LATENCY_MODE: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
/// Standard CodecAPI attribute configuring worker threads for H.264 slice/frame decoding.
const CODECAPI_AV_DEC_NUM_WORKER_THREADS: GUID =
    GUID::from_u128(0x9561c3e8_ea9e_4435_9b1e_a93e691894d8);

/// Enumerates all selectable Windows video decoding backends (`auto`, physical DXGI GPUs, and
/// CPU software fallback) for the desktop Settings UI.
pub fn list_video_decode_adapters() -> Vec<VideoAdapterInfo> {
    let mut list = vec![VideoAdapterInfo {
        id: "auto".into(),
        name: "自动选择（优先 GPU 硬解）".into(),
    }];

    for (idx, name) in enumerate_physical_dxgi_adapters() {
        list.push(VideoAdapterInfo {
            id: format!("dxgi:{idx}"),
            name: format!("GPU 硬解 · {name}"),
        });
    }

    list.push(VideoAdapterInfo {
        id: "software".into(),
        name: "仅 CPU 软解（MediaFoundation SW）".into(),
    });
    list
}

fn enumerate_physical_dxgi_adapters() -> Vec<(u32, String)> {
    let mut result = Vec::new();
    // SAFETY: Standard read-only DXGI adapter enumeration.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return result;
        };
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            if let Ok(desc) = adapter.GetDesc1() {
                let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
                if !is_sw {
                    let end = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..end])
                        .trim()
                        .to_string();
                    if !name.is_empty() {
                        result.push((idx, name));
                    }
                }
            }
            idx += 1;
        }
    }
    result
}

struct D3d11HwContext {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    _dxgi_manager: IMFDXGIDeviceManager,
    staging_tex: Option<(u32, u32, ID3D11Texture2D)>,
}

struct MfRuntime {
    mft: IMFTransform,
    d3d11: Option<D3d11HwContext>,
    backend_label: String,
    coded_width: usize,
    coded_height: usize,
    visible_width: usize,
    visible_height: usize,
    stride: usize,
    output_buf_size: u32,
    provides_samples: bool,
    sample_clock: VideoSampleClock,
}

#[derive(Default)]
struct VideoSampleClock {
    last_capture_timestamp_us: Option<u64>,
    sample_time_100ns: i64,
}

impl VideoSampleClock {
    fn next(&mut self, capture_timestamp_us: u64) -> (i64, i64) {
        // Media Foundation uses 100 ns units. Preserve mobile capture cadence rather
        // than manufacturing 30 fps timestamps for a 60 fps camera.
        let delta_us = self
            .last_capture_timestamp_us
            .and_then(|last| capture_timestamp_us.checked_sub(last))
            .filter(|delta| (5_000..=100_000).contains(delta))
            .unwrap_or(16_667);
        let duration = i64::try_from(delta_us.saturating_mul(10)).unwrap_or(166_670);
        self.sample_time_100ns = self.sample_time_100ns.saturating_add(duration);
        self.last_capture_timestamp_us = Some(capture_timestamp_us);
        (self.sample_time_100ns, duration)
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        // SAFETY: Matches `MFStartup` called when `MfRuntime` was created on this thread.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

/// Windows Media Foundation H.264 Annex-B decoder with optional D3D11 GPU hardware acceleration.
///
/// The COM/MF/D3D11 objects are initialized lazily on the first `decode()` call so they live
/// exclusively on the dedicated decoder thread after `Box<dyn VideoDecoder>` is moved across
/// threads.
pub struct MfH264Decoder {
    adapter_pref: String,
    backend_label: String,
    runtime: Option<MfRuntime>,
}

// SAFETY: `MfH264Decoder` is constructed with `runtime: None` and only initializes COM/MF/D3D11
// state lazily on the single thread that owns and calls `decode(&mut self, ...)`.
unsafe impl Send for MfH264Decoder {}

impl MfH264Decoder {
    /// Creates an auto-selected Media Foundation H.264 decoder (prefers D3D11 GPU hardware decode).
    pub fn new() -> Result<Self, VideoDecodeError> {
        Self::new_with_adapter("auto")
    }

    /// Probes Media Foundation and the requested adapter (`"auto"`, `"dxgi:<idx>"`, or `"software"`),
    /// then returns a lazily-initialized decoder handle ready to move to the decoder thread.
    pub fn new_with_adapter(adapter_pref: &str) -> Result<Self, VideoDecodeError> {
        let pref = if adapter_pref.trim().is_empty() {
            "auto".to_string()
        } else {
            adapter_pref.trim().to_string()
        };
        let probe = MfRuntime::init(&pref)?;
        let backend_label = probe.backend_label.clone();
        drop(probe);
        Ok(Self {
            adapter_pref: pref,
            backend_label,
            runtime: None,
        })
    }
}

impl VideoDecoder for MfH264Decoder {
    fn backend_name(&self) -> &str {
        self.runtime
            .as_ref()
            .map(|r| r.backend_label.as_str())
            .unwrap_or(self.backend_label.as_str())
    }

    fn decode(
        &mut self,
        annex_b: &[u8],
        capture_timestamp_us: u64,
    ) -> Result<Option<DecodedBgraFrame>, VideoDecodeError> {
        if annex_b.is_empty() {
            return Ok(None);
        }
        if self.runtime.is_none() {
            let rt = MfRuntime::init(&self.adapter_pref)?;
            self.backend_label = rt.backend_label.clone();
            self.runtime = Some(rt);
        }
        let rt = self
            .runtime
            .as_mut()
            .ok_or_else(|| VideoDecodeError("Media Foundation runtime unavailable".into()))?;
        rt.decode_access_unit(annex_b, capture_timestamp_us)
    }
}

impl MfRuntime {
    fn init(adapter_pref: &str) -> Result<Self, VideoDecodeError> {
        // SAFETY: Initializes COM apartment and Windows Media Foundation on the calling thread.
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                return Err(VideoDecodeError(format!("CoInitializeEx failed: {hr:?}")));
            }
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
                .map_err(|err| VideoDecodeError(format!("MFStartup failed: {err}")))?;
        }

        match Self::create_transform(adapter_pref) {
            Ok(rt) => Ok(rt),
            Err(err) => {
                // SAFETY: Roll back `MFStartup` on initialization failure.
                unsafe {
                    let _ = MFShutdown();
                }
                Err(err)
            }
        }
    }

    fn create_transform(adapter_pref: &str) -> Result<Self, VideoDecodeError> {
        // SAFETY: Instantiates Microsoft's built-in H.264 MFT, optionally binds a D3D11 DXGI
        // device manager for GPU hardware acceleration, and configures H.264 -> NV12 types.
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264_DECODER_MFT, None, CLSCTX_INPROC_SERVER).map_err(
                    |err| VideoDecodeError(format!("CoCreateInstance(MSH264DecoderMFT): {err}")),
                )?;

            if let Ok(attrs) = mft.GetAttributes() {
                let _ = attrs.SetUINT32(&CODECAPI_AV_LOW_LATENCY_MODE, 1);
                let _ = attrs.SetUINT32(&CODECAPI_AV_DEC_NUM_WORKER_THREADS, 4);
            }

            let (d3d11, backend_label) = if adapter_pref.eq_ignore_ascii_case("software") {
                (None, "MediaFoundation (SW)".to_string())
            } else {
                match try_bind_d3d11_manager(&mft, adapter_pref) {
                    Some((ctx, gpu_name)) => (Some(ctx), format!("D3D11 HW · {gpu_name}")),
                    None => (None, "MediaFoundation (SW)".to_string()),
                }
            };

            let in_type = MFCreateMediaType()
                .map_err(|err| VideoDecodeError(format!("MFCreateMediaType(in): {err}")))?;
            in_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|err| VideoDecodeError(format!("SetGUID(major): {err}")))?;
            in_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|err| VideoDecodeError(format!("SetGUID(H264): {err}")))?;
            mft.SetInputType(0, &in_type, 0)
                .map_err(|err| VideoDecodeError(format!("SetInputType(H264): {err}")))?;

            let mut rt = Self {
                mft,
                d3d11,
                backend_label,
                coded_width: 0,
                coded_height: 0,
                visible_width: 0,
                visible_height: 0,
                stride: 0,
                output_buf_size: 0,
                provides_samples: false,
                sample_clock: VideoSampleClock::default(),
            };
            rt.configure_nv12_output()?;

            let _ = rt.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
            let _ = rt.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            Ok(rt)
        }
    }

    fn configure_nv12_output(&mut self) -> Result<(), VideoDecodeError> {
        // SAFETY: Queries available output types on stream 0 and selects `MFVideoFormat_NV12`.
        unsafe {
            let mut chosen: Option<IMFMediaType> = None;
            for idx in 0..32u32 {
                let Ok(candidate) = self.mft.GetOutputAvailableType(0, idx) else {
                    break;
                };
                if let Ok(subtype) = candidate.GetGUID(&MF_MT_SUBTYPE)
                    && subtype == MFVideoFormat_NV12
                {
                    chosen = Some(candidate);
                    break;
                }
            }
            let out_type = chosen.ok_or_else(|| {
                VideoDecodeError("NV12 output type not offered by H264 MFT".into())
            })?;
            self.mft
                .SetOutputType(0, &out_type, 0)
                .map_err(|err| VideoDecodeError(format!("SetOutputType(NV12): {err}")))?;

            let current = self.mft.GetOutputCurrentType(0).unwrap_or(out_type);
            self.refresh_output_geometry(&current);

            let stream_info = self
                .mft
                .GetOutputStreamInfo(0)
                .map_err(|err| VideoDecodeError(format!("GetOutputStreamInfo: {err}")))?;
            self.output_buf_size = stream_info
                .cbSize
                .max((self.stride.max(self.coded_width) * self.coded_height * 3 / 2) as u32);
            self.provides_samples =
                (stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            Ok(())
        }
    }

    fn refresh_output_geometry(&mut self, media_type: &IMFMediaType) {
        // SAFETY: Reads standard Media Foundation frame size, stride, and aperture attributes.
        unsafe {
            if let Ok(packed_size) = media_type.GetUINT64(&MF_MT_FRAME_SIZE) {
                let w = (packed_size >> 32) as usize;
                let h = (packed_size & 0xFFFF_FFFF) as usize;
                self.coded_width = w;
                self.coded_height = h;
                self.visible_width = w;
                self.visible_height = h;
            }
            if let Ok(raw_stride) = media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                let signed = raw_stride as i32;
                self.stride = signed.unsigned_abs() as usize;
            } else {
                self.stride = self.coded_width;
            }
            let mut area = MFVideoArea::default();
            let mut blob_size = 0u32;
            let area_bytes = std::slice::from_raw_parts_mut(
                ptr::from_mut(&mut area).cast::<u8>(),
                std::mem::size_of::<MFVideoArea>(),
            );
            if media_type
                .GetBlob(
                    &MF_MT_MINIMUM_DISPLAY_APERTURE,
                    area_bytes,
                    Some(&mut blob_size),
                )
                .is_ok()
                && area.Area.cx > 0
                && area.Area.cy > 0
            {
                self.visible_width = (area.Area.cx as usize).min(self.coded_width);
                self.visible_height = (area.Area.cy as usize).min(self.coded_height);
            }
        }
    }

    fn decode_access_unit(
        &mut self,
        annex_b: &[u8],
        capture_timestamp_us: u64,
    ) -> Result<Option<DecodedBgraFrame>, VideoDecodeError> {
        // SAFETY: Feeds one H.264 Annex-B sample into the MFT and drains any ready NV12 frames.
        unsafe {
            let sample = MFCreateSample()
                .map_err(|err| VideoDecodeError(format!("MFCreateSample: {err}")))?;
            let buffer = MFCreateMemoryBuffer(annex_b.len() as u32)
                .map_err(|err| VideoDecodeError(format!("MFCreateMemoryBuffer: {err}")))?;

            let mut dst_ptr: *mut u8 = ptr::null_mut();
            buffer
                .Lock(&mut dst_ptr, None, None)
                .map_err(|err| VideoDecodeError(format!("InputBuffer::Lock: {err}")))?;
            ptr::copy_nonoverlapping(annex_b.as_ptr(), dst_ptr, annex_b.len());
            let _ = buffer.Unlock();
            buffer
                .SetCurrentLength(annex_b.len() as u32)
                .map_err(|err| VideoDecodeError(format!("SetCurrentLength: {err}")))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|err| VideoDecodeError(format!("AddBuffer: {err}")))?;

            let (sample_time, duration) = self.sample_clock.next(capture_timestamp_us);
            let _ = sample.SetSampleTime(sample_time);
            let _ = sample.SetSampleDuration(duration);

            if self.mft.ProcessInput(0, &sample, 0).is_err() {
                let _ = self.drain_output()?;
                self.mft
                    .ProcessInput(0, &sample, 0)
                    .map_err(|err| VideoDecodeError(format!("ProcessInput: {err}")))?;
            }

            self.drain_output()
        }
    }

    fn drain_output(&mut self) -> Result<Option<DecodedBgraFrame>, VideoDecodeError> {
        let mut newest: Option<DecodedBgraFrame> = None;

        // SAFETY: Pulls decoded NV12 samples from MFT stream 0 until `NEED_MORE_INPUT`.
        unsafe {
            for _ in 0..8 {
                let alloc_sample = if self.provides_samples {
                    None
                } else {
                    let s = MFCreateSample()
                        .map_err(|err| VideoDecodeError(format!("MFCreateSample(out): {err}")))?;
                    let buf_len = self.output_buf_size.max(64 * 1024);
                    let b = MFCreateMemoryBuffer(buf_len).map_err(|err| {
                        VideoDecodeError(format!("MFCreateMemoryBuffer(out): {err}"))
                    })?;
                    s.AddBuffer(&b)
                        .map_err(|err| VideoDecodeError(format!("AddBuffer(out): {err}")))?;
                    Some(s)
                };

                let mut output_buffers = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(alloc_sample),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let res = self.mft.ProcessOutput(0, &mut output_buffers, &mut status);

                // Always reclaim ownership of `pSample` and `pEvents` so COM refcounts never leak.
                let [out_buf] = output_buffers;
                let out_sample = ManuallyDrop::into_inner(out_buf.pSample);
                let _out_events = ManuallyDrop::into_inner(out_buf.pEvents);

                match res {
                    Ok(()) => {
                        if let Some(sample) = out_sample
                            && let Some(frame) = self.extract_nv12_to_bgra(&sample)?
                        {
                            newest = Some(frame);
                        }
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.configure_nv12_output()?;
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        break;
                    }
                    Err(err) => {
                        return Err(VideoDecodeError(format!("ProcessOutput: {err}")));
                    }
                }
            }
        }

        Ok(newest)
    }

    fn extract_nv12_to_bgra(
        &mut self,
        sample: &IMFSample,
    ) -> Result<Option<DecodedBgraFrame>, VideoDecodeError> {
        let w = self.visible_width;
        let h = self.visible_height;
        if w == 0 || h == 0 || self.coded_height == 0 {
            return Ok(None);
        }

        // SAFETY: Prefer zero-copy D3D11 GPU surface staging readback when hardware decoding is
        // active; otherwise lock `IMF2DBuffer` or `IMFMediaBuffer` in system memory.
        unsafe {
            let media_buf: IMFMediaBuffer = sample
                .GetBufferByIndex(0)
                .or_else(|_| sample.ConvertToContiguousBuffer())
                .map_err(|err| VideoDecodeError(format!("GetBufferByIndex: {err}")))?;

            let mut bgra = vec![0u8; w * h * 4];

            if let Some(d3d) = self.d3d11.as_mut()
                && let Ok(dxgi_buf) = media_buf.cast::<IMFDXGIBuffer>()
            {
                let mut raw_tex: *mut std::ffi::c_void = ptr::null_mut();
                if dxgi_buf
                    .GetResource(&ID3D11Texture2D::IID, &mut raw_tex)
                    .is_ok()
                    && !raw_tex.is_null()
                {
                    let gpu_tex = ID3D11Texture2D::from_raw(raw_tex);
                    let subresource = dxgi_buf.GetSubresourceIndex().unwrap_or(0);
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    gpu_tex.GetDesc(&mut desc);
                    let tex_w = desc.Width;
                    let tex_h = desc.Height;

                    let need_new_staging = d3d
                        .staging_tex
                        .as_ref()
                        .is_none_or(|(sw, sh, _)| *sw != tex_w || *sh != tex_h);
                    if need_new_staging {
                        let staging_desc = D3D11_TEXTURE2D_DESC {
                            Width: tex_w,
                            Height: tex_h,
                            MipLevels: 1,
                            ArraySize: 1,
                            Format: desc.Format,
                            SampleDesc: desc.SampleDesc,
                            Usage: D3D11_USAGE_STAGING,
                            BindFlags: 0,
                            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                            MiscFlags: 0,
                        };
                        let mut created: Option<ID3D11Texture2D> = None;
                        d3d.device
                            .CreateTexture2D(&staging_desc, None, Some(&mut created))
                            .map_err(|err| {
                                VideoDecodeError(format!("CreateTexture2D(staging): {err}"))
                            })?;
                        if let Some(st) = created {
                            d3d.staging_tex = Some((tex_w, tex_h, st));
                        }
                    }

                    if let Some((_, _, staging)) = d3d.staging_tex.as_ref() {
                        d3d.context.CopySubresourceRegion(
                            staging,
                            0,
                            0,
                            0,
                            0,
                            &gpu_tex,
                            subresource,
                            None,
                        );
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        d3d.context
                            .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                            .map_err(|err| {
                                VideoDecodeError(format!("D3D11::Map(staging): {err}"))
                            })?;
                        let stride = mapped.RowPitch as usize;
                        let plane_h = tex_h as usize;
                        let total_needed = stride * plane_h * 3 / 2;
                        if stride >= w && plane_h >= h && !mapped.pData.is_null() {
                            let src =
                                std::slice::from_raw_parts(mapped.pData.cast::<u8>(), total_needed);
                            nv12_to_bgra_fast(src, stride, plane_h, w, h, &mut bgra);
                        }
                        d3d.context.Unmap(staging, 0);
                        return Ok(Some(DecodedBgraFrame {
                            width: w as u32,
                            height: h as u32,
                            bgra_pixels: bgra,
                        }));
                    }
                }
            }

            match media_buf.cast::<IMF2DBuffer>() {
                Ok(buf2d) => {
                    let mut scanline0: *mut u8 = ptr::null_mut();
                    let mut pitch: i32 = 0;
                    buf2d
                        .Lock2D(&mut scanline0, &mut pitch)
                        .map_err(|err| VideoDecodeError(format!("IMF2DBuffer::Lock2D: {err}")))?;
                    let stride = pitch.unsigned_abs() as usize;
                    let total_needed = stride * self.coded_height * 3 / 2;
                    let src = std::slice::from_raw_parts(scanline0, total_needed);
                    nv12_to_bgra_fast(src, stride, self.coded_height, w, h, &mut bgra);
                    let _ = buf2d.Unlock2D();
                }
                Err(err) if err.code() == E_NOINTERFACE => {
                    let mut ptr_raw: *mut u8 = ptr::null_mut();
                    let mut cur_len: u32 = 0;
                    media_buf
                        .Lock(&mut ptr_raw, None, Some(&mut cur_len))
                        .map_err(|e| VideoDecodeError(format!("IMFMediaBuffer::Lock: {e}")))?;
                    let stride = self.stride.max(self.coded_width);
                    let avail = cur_len as usize;
                    let plane_h = if stride > 0 && avail >= stride * self.coded_height * 3 / 2 {
                        self.coded_height
                    } else {
                        h
                    };
                    if stride >= w && avail >= stride * plane_h * 3 / 2 {
                        let src = std::slice::from_raw_parts(ptr_raw, avail);
                        nv12_to_bgra_fast(src, stride, plane_h, w, h, &mut bgra);
                    }
                    let _ = media_buf.Unlock();
                }
                Err(err) => {
                    return Err(VideoDecodeError(format!("cast IMF2DBuffer: {err}")));
                }
            }

            Ok(Some(DecodedBgraFrame {
                width: w as u32,
                height: h as u32,
                bgra_pixels: bgra,
            }))
        }
    }
}

/// Attempts to create a D3D11 video-capable device on the requested DXGI GPU adapter and attach it
/// to the H.264 MFT via `MFT_MESSAGE_SET_D3D_MANAGER`.
unsafe fn try_bind_d3d11_manager(
    mft: &IMFTransform,
    adapter_pref: &str,
) -> Option<(D3d11HwContext, String)> {
    // SAFETY: Caller ensures COM and Media Foundation are initialized on this thread.
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        let requested_idx: Option<u32> = adapter_pref
            .strip_prefix("dxgi:")
            .and_then(|s| s.parse::<u32>().ok());

        let mut chosen_adapter: Option<(IDXGIAdapter1, String)> = None;
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            if let Ok(desc) = adapter.GetDesc1() {
                let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
                if !is_sw && (requested_idx.is_none() || requested_idx == Some(idx)) {
                    let end = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..end])
                        .trim()
                        .to_string();
                    chosen_adapter = Some((adapter, name));
                    break;
                }
            }
            idx += 1;
        }
        let (adapter1, gpu_name) = chosen_adapter?;
        let adapter: IDXGIAdapter = adapter1.cast().ok()?;

        let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            flags,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .ok()?;
        let device = device?;
        let context = context?;

        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }

        let mut reset_token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut reset_token, &mut manager).ok()?;
        let manager = manager?;
        manager.ResetDevice(&device, reset_token).ok()?;

        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
            .ok()?;

        Some((
            D3d11HwContext {
                device,
                context,
                _dxgi_manager: manager,
                staging_tex: None,
            },
            gpu_name,
        ))
    }
}

/// Fast fixed-point integer NV12 (BT.601 studio range) to tightly packed BGRA8 converter.
/// Uses slice iterators (`chunks_exact`) to eliminate bounds checks and enable LLVM auto-vectorization.
#[inline]
fn nv12_to_bgra_fast(
    nv12: &[u8],
    stride: usize,
    uv_plane_height: usize,
    width: usize,
    height: usize,
    bgra: &mut [u8],
) {
    let uv_base = stride * uv_plane_height;
    let even_width = width & !1;
    for y in 0..height {
        let y_row = &nv12[y * stride..y * stride + width];
        let uv_row_start = uv_base + (y >> 1) * stride;
        let uv_row = &nv12[uv_row_start..uv_row_start + even_width.max(2).min(stride)];
        let dst_row = &mut bgra[y * width * 4..(y + 1) * width * 4];

        for ((y_pair, uv_pair), dst_pair) in y_row[..even_width]
            .chunks_exact(2)
            .zip(uv_row.chunks_exact(2))
            .zip(dst_row[..even_width * 4].chunks_exact_mut(8))
        {
            let u = i32::from(uv_pair[0]) - 128;
            let v = i32::from(uv_pair[1]) - 128;

            let r_uv = 409 * v + 128;
            let g_uv = -100 * u - 208 * v + 128;
            let b_uv = 516 * u + 128;

            let c0 = 298 * (i32::from(y_pair[0]) - 16);
            dst_pair[0] = ((c0 + b_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[1] = ((c0 + g_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[2] = ((c0 + r_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[3] = 255;

            let c1 = 298 * (i32::from(y_pair[1]) - 16);
            dst_pair[4] = ((c1 + b_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[5] = ((c1 + g_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[6] = ((c1 + r_uv) >> 8).clamp(0, 255) as u8;
            dst_pair[7] = 255;
        }
        if width % 2 == 1 {
            let x = width - 1;
            let uv_idx = (x & !1).min(uv_row.len().saturating_sub(2));
            let u = i32::from(uv_row[uv_idx]) - 128;
            let v = i32::from(uv_row[uv_idx + 1]) - 128;
            let c = 298 * (i32::from(y_row[x]) - 16);
            let o = x * 4;
            dst_row[o] = ((c + 516 * u + 128) >> 8).clamp(0, 255) as u8;
            dst_row[o + 1] = ((c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            dst_row[o + 2] = ((c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            dst_row[o + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run manually with `cargo test -p relay-windows profile_720p_decode -- --ignored --nocapture`
    /// to separate host decode capacity from phone and Wi-Fi behavior.
    #[test]
    #[ignore]
    fn profile_720p_decode() {
        use openh264::{
            encoder::Encoder,
            formats::{RgbSliceU8, YUVBuffer},
        };
        use std::time::Instant;

        let (width, height) = (1280usize, 720usize);
        let rgb = vec![128u8; width * height * 3];
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (width, height)));
        let annex_b = Encoder::new()
            .expect("encoder")
            .encode(&yuv)
            .expect("keyframe")
            .to_vec();
        let mut decoder = MfH264Decoder::new().expect("Media Foundation decoder");
        let started = Instant::now();
        let mut decoded = 0;
        for frame in 0..60 {
            if decoder
                .decode(&annex_b, frame * 16_667)
                .expect("decode")
                .is_some()
            {
                decoded += 1;
            }
        }
        let elapsed = started.elapsed();
        eprintln!(
            "720p H.264: {decoded} output frames in {elapsed:?}, {:.1} fps",
            decoded as f64 / elapsed.as_secs_f64()
        );
        assert!(decoded > 0);
    }

    #[test]
    fn sample_clock_preserves_sixty_fps_cadence_and_recovers_from_clock_reset() {
        let mut clock = VideoSampleClock::default();
        let (first, _) = clock.next(1_000_000);
        let (second, duration) = clock.next(1_016_667);
        assert_eq!(second - first, 166_670);
        assert_eq!(duration, 166_670);

        let (after_reset, reset_duration) = clock.next(100);
        assert_eq!(after_reset - second, 166_670);
        assert_eq!(reset_duration, 166_670);
    }

    #[test]
    fn mf_h264_decoder_probes_successfully_on_windows() {
        let decoder = MfH264Decoder::new().expect("Windows built-in H.264 MFT should initialize");
        assert!(
            decoder.backend_name().starts_with("D3D11 HW")
                || decoder.backend_name().starts_with("MediaFoundation")
        );
    }

    #[test]
    fn lists_auto_and_software_adapters_plus_physical_gpus() {
        let adapters = list_video_decode_adapters();
        assert!(adapters.iter().any(|a| a.id == "auto"));
        assert!(adapters.iter().any(|a| a.id == "software"));
    }

    #[test]
    fn nv12_to_bgra_converts_neutral_gray_accurately() {
        let (w, h) = (4usize, 2usize);
        let mut nv12 = vec![128u8; w * h * 3 / 2];
        nv12[..w * h].fill(128);
        let mut bgra = vec![0u8; w * h * 4];
        nv12_to_bgra_fast(&nv12, w, h, w, h, &mut bgra);
        for px in bgra.chunks_exact(4) {
            assert!((126..=134).contains(&px[0]));
            assert!((126..=134).contains(&px[1]));
            assert!((126..=134).contains(&px[2]));
            assert_eq!(px[3], 255);
        }
    }
}
