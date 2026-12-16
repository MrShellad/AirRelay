// Thin Media Foundation custom media source DLL for Windows 11 `MFCreateVirtualCamera`.
// Exposes CLSID `{7A9E4C2B-6F1D-4E8A-B3C5-9D2E1F0A8B4C}` ("AirRelay Camera") backed by
// `SharedFrameReader` (`Local\AirRelayVirtualCameraFrame`).

#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mferror.h>
#include <wrl/client.h>

#include <atomic>
#include <mutex>

#include "../include/airrelay_vcam_ipc.h"
#include "SharedFrameReader.h"

using Microsoft::WRL::ComPtr;

// {7A9E4C2B-6F1D-4E8A-B3C5-9D2E1F0A8B4C}
static const CLSID CLSID_AirRelayVirtualCameraSource = {
    0x7a9e4c2b, 0x6f1d, 0x4e8a, {0xb3, 0xc5, 0x9d, 0x2e, 0x1f, 0x0a, 0x8b, 0x4c}
};

static HMODULE g_module = nullptr;
static std::atomic<LONG> g_dll_ref_count{0};

namespace {

constexpr UINT32 kDefaultWidth = 1280;
constexpr UINT32 kDefaultHeight = 720;
constexpr UINT32 kDefaultFps = 30;
constexpr LONGLONG kFrameDuration100ns = 10'000'000LL / kDefaultFps;

HRESULT CreateRgb32MediaType(UINT32 width, UINT32 height, IMFMediaType** out_type) {
    ComPtr<IMFMediaType> mt;
    HRESULT hr = MFCreateMediaType(&mt);
    if (FAILED(hr)) return hr;
    hr = mt->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    if (FAILED(hr)) return hr;
    hr = mt->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_RGB32);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeSize(mt.Get(), MF_MT_FRAME_SIZE, width, height);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeRatio(mt.Get(), MF_MT_FRAME_RATE, kDefaultFps, 1);
    if (FAILED(hr)) return hr;
    hr = MFSetAttributeRatio(mt.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_DEFAULT_STRIDE, width * 4);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_FIXED_SIZE_SAMPLES, TRUE);
    if (FAILED(hr)) return hr;
    hr = mt->SetUINT32(MF_MT_SAMPLE_SIZE, width * height * 4);
    if (FAILED(hr)) return hr;
    *out_type = mt.Detach();
    return S_OK;
}

class AirRelayMediaSource;

class AirRelayMediaStream final : public IMFMediaStream {
public:
    AirRelayMediaStream(AirRelayMediaSource* parent, IMFStreamDescriptor* sd)
        : parent_(parent), stream_desc_(sd) {
        g_dll_ref_count.fetch_add(1, std::memory_order_relaxed);
        MFCreateEventQueue(&event_queue_);
    }

    ~AirRelayMediaStream() {
        g_dll_ref_count.fetch_sub(1, std::memory_order_relaxed);
    }

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == IID_IUnknown || riid == IID_IMFMediaEventGenerator || riid == IID_IMFMediaStream) {
            *ppv = static_cast<IMFMediaStream*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    ULONG STDMETHODCALLTYPE AddRef() override {
        return ref_count_.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG n = ref_count_.fetch_sub(1, std::memory_order_acq_rel) - 1;
        if (n == 0) delete this;
        return n;
    }

    HRESULT STDMETHODCALLTYPE GetEvent(DWORD flags, IMFMediaEvent** ev) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->GetEvent(flags, ev) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE BeginGetEvent(IMFAsyncCallback* cb, IUnknown* state) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->BeginGetEvent(cb, state) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE EndGetEvent(IMFAsyncResult* res, IMFMediaEvent** ev) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->EndGetEvent(res, ev) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE QueueEvent(MediaEventType met, REFGUID ext, HRESULT status, const PROPVARIANT* val) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->QueueEventParamVar(met, ext, status, val) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE GetMediaSource(IMFMediaSource** source) override;

    HRESULT STDMETHODCALLTYPE GetStreamDescriptor(IMFStreamDescriptor** sd) override {
        if (!sd) return E_POINTER;
        *sd = stream_desc_.Get();
        (*sd)->AddRef();
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE RequestSample(IUnknown* token) override {
        std::lock_guard<std::mutex> lock(mu_);
        if (!event_queue_) return MF_E_SHUTDOWN;

        const DWORD byte_len = kDefaultWidth * kDefaultHeight * 4;
        ComPtr<IMFMediaBuffer> buffer;
        HRESULT hr = MFCreateMemoryBuffer(byte_len, &buffer);
        if (FAILED(hr)) return hr;

        BYTE* data = nullptr;
        hr = buffer->Lock(&data, nullptr, nullptr);
        if (FAILED(hr)) return hr;

        uint64_t ts_us = 0;
        reader_.ReadFrameBgra32(kDefaultWidth, kDefaultHeight, data, ts_us);
        buffer->Unlock();
        buffer->SetCurrentLength(byte_len);

        ComPtr<IMFSample> sample;
        hr = MFCreateSample(&sample);
        if (FAILED(hr)) return hr;
        sample->AddBuffer(buffer.Get());
        sample->SetSampleTime(sample_time_100ns_);
        sample->SetSampleDuration(kFrameDuration100ns);
        sample_time_100ns_ += kFrameDuration100ns;
        if (token) {
            sample->SetUnknown(MFSampleExtension_Token, token);
        }

        return event_queue_->QueueEventParamUnk(MEMediaSample, GUID_NULL, S_OK, sample.Get());
    }

    void Start(const PROPVARIANT* start_pos) {
        std::lock_guard<std::mutex> lock(mu_);
        if (event_queue_) {
            event_queue_->QueueEventParamVar(MEStreamStarted, GUID_NULL, S_OK, start_pos);
        }
    }

    void Stop() {
        std::lock_guard<std::mutex> lock(mu_);
        if (event_queue_) {
            event_queue_->QueueEventParamVar(MEStreamStopped, GUID_NULL, S_OK, nullptr);
        }
    }

    void Shutdown() {
        std::lock_guard<std::mutex> lock(mu_);
        reader_.Unmap();
        if (event_queue_) {
            event_queue_->Shutdown();
            event_queue_.Reset();
        }
    }

private:
    std::atomic<ULONG> ref_count_{1};
    std::mutex mu_;
    AirRelayMediaSource* parent_;
    ComPtr<IMFStreamDescriptor> stream_desc_;
    ComPtr<IMFMediaEventQueue> event_queue_;
    airrelay::SharedFrameReader reader_;
    LONGLONG sample_time_100ns_ = 0;
};

class AirRelayMediaSource final : public IMFMediaSource {
public:
    AirRelayMediaSource() {
        g_dll_ref_count.fetch_add(1, std::memory_order_relaxed);
        MFCreateEventQueue(&event_queue_);

        ComPtr<IMFMediaType> mt;
        if (SUCCEEDED(CreateRgb32MediaType(kDefaultWidth, kDefaultHeight, &mt))) {
            IMFMediaType* types[] = {mt.Get()};
            ComPtr<IMFStreamDescriptor> sd;
            if (SUCCEEDED(MFCreateStreamDescriptor(0, 1, types, &sd))) {
                ComPtr<IMFMediaTypeHandler> handler;
                if (SUCCEEDED(sd->GetMediaTypeHandler(&handler))) {
                    handler->SetCurrentMediaType(mt.Get());
                }
                IMFStreamDescriptor* sds[] = {sd.Get()};
                MFCreatePresentationDescriptor(1, sds, &pres_desc_);
                if (pres_desc_) {
                    pres_desc_->SelectStream(0);
                }
                stream_.Attach(new AirRelayMediaStream(this, sd.Get()));
            }
        }
    }

    ~AirRelayMediaSource() {
        g_dll_ref_count.fetch_sub(1, std::memory_order_relaxed);
    }

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == IID_IUnknown || riid == IID_IMFMediaEventGenerator || riid == IID_IMFMediaSource) {
            *ppv = static_cast<IMFMediaSource*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    ULONG STDMETHODCALLTYPE AddRef() override {
        return ref_count_.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG n = ref_count_.fetch_sub(1, std::memory_order_acq_rel) - 1;
        if (n == 0) delete this;
        return n;
    }

    HRESULT STDMETHODCALLTYPE GetEvent(DWORD flags, IMFMediaEvent** ev) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->GetEvent(flags, ev) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE BeginGetEvent(IMFAsyncCallback* cb, IUnknown* state) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->BeginGetEvent(cb, state) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE EndGetEvent(IMFAsyncResult* res, IMFMediaEvent** ev) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->EndGetEvent(res, ev) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE QueueEvent(MediaEventType met, REFGUID ext, HRESULT status, const PROPVARIANT* val) override {
        std::lock_guard<std::mutex> lock(mu_);
        return event_queue_ ? event_queue_->QueueEventParamVar(met, ext, status, val) : MF_E_SHUTDOWN;
    }

    HRESULT STDMETHODCALLTYPE GetCharacteristics(DWORD* characteristics) override {
        if (!characteristics) return E_POINTER;
        *characteristics = MFMEDIASOURCE_IS_LIVE;
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE CreatePresentationDescriptor(IMFPresentationDescriptor** pd) override {
        if (!pd || !pres_desc_) return E_POINTER;
        return pres_desc_->Clone(pd);
    }

    HRESULT STDMETHODCALLTYPE Start(IMFPresentationDescriptor*, const GUID*, const PROPVARIANT* start_pos) override {
        std::lock_guard<std::mutex> lock(mu_);
        if (!event_queue_ || !stream_) return MF_E_SHUTDOWN;
        event_queue_->QueueEventParamUnk(MENewStream, GUID_NULL, S_OK, stream_.Get());
        event_queue_->QueueEventParamVar(MESourceStarted, GUID_NULL, S_OK, start_pos);
        stream_->Start(start_pos);
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE Stop() override {
        std::lock_guard<std::mutex> lock(mu_);
        if (stream_) stream_->Stop();
        if (event_queue_) {
            event_queue_->QueueEventParamVar(MESourceStopped, GUID_NULL, S_OK, nullptr);
        }
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE Pause() override {
        return MF_E_INVALID_STATE_TRANSITION;
    }

    HRESULT STDMETHODCALLTYPE Shutdown() override {
        std::lock_guard<std::mutex> lock(mu_);
        if (stream_) {
            stream_->Shutdown();
            stream_.Reset();
        }
        if (event_queue_) {
            event_queue_->Shutdown();
            event_queue_.Reset();
        }
        return S_OK;
    }

private:
    std::atomic<ULONG> ref_count_{1};
    std::mutex mu_;
    ComPtr<IMFMediaEventQueue> event_queue_;
    ComPtr<IMFPresentationDescriptor> pres_desc_;
    ComPtr<AirRelayMediaStream> stream_;
};

HRESULT STDMETHODCALLTYPE AirRelayMediaStream::GetMediaSource(IMFMediaSource** source) {
    if (!source || !parent_) return E_POINTER;
    *source = parent_;
    parent_->AddRef();
    return S_OK;
}

class AirRelayClassFactory final : public IClassFactory {
public:
    AirRelayClassFactory() { g_dll_ref_count.fetch_add(1, std::memory_order_relaxed); }
    ~AirRelayClassFactory() { g_dll_ref_count.fetch_sub(1, std::memory_order_relaxed); }

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == IID_IUnknown || riid == IID_IClassFactory) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }

    ULONG STDMETHODCALLTYPE AddRef() override {
        return ref_count_.fetch_add(1, std::memory_order_relaxed) + 1;
    }

    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG n = ref_count_.fetch_sub(1, std::memory_order_acq_rel) - 1;
        if (n == 0) delete this;
        return n;
    }

    HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown* outer, REFIID riid, void** ppv) override {
        if (outer != nullptr) return CLASS_E_NOAGGREGATION;
        ComPtr<AirRelayMediaSource> src;
        src.Attach(new AirRelayMediaSource());
        return src->QueryInterface(riid, ppv);
    }

    HRESULT STDMETHODCALLTYPE LockServer(BOOL lock) override {
        if (lock) g_dll_ref_count.fetch_add(1, std::memory_order_relaxed);
        else g_dll_ref_count.fetch_sub(1, std::memory_order_relaxed);
        return S_OK;
    }

private:
    std::atomic<ULONG> ref_count_{1};
};

} // namespace

BOOL APIENTRY DllMain(HMODULE module, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_module = module;
        DisableThreadLibraryCalls(module);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow() {
    return g_dll_ref_count.load(std::memory_order_acquire) == 0 ? S_OK : S_FALSE;
}

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID* ppv) {
    if (rclsid != CLSID_AirRelayVirtualCameraSource) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    ComPtr<AirRelayClassFactory> factory;
    factory.Attach(new AirRelayClassFactory());
    return factory->QueryInterface(riid, ppv);
}

STDAPI DllRegisterServer() {
    wchar_t module_path[MAX_PATH] = {};
    if (GetModuleFileNameW(g_module, module_path, MAX_PATH) == 0) {
        return HRESULT_FROM_WIN32(GetLastError());
    }
    const wchar_t* subkey = L"SOFTWARE\\Classes\\CLSID\\" AIRRELAY_VCAM_CLSID_STR L"\\InprocServer32";
    HKEY key = nullptr;
    LONG rc = RegCreateKeyExW(HKEY_CURRENT_USER, subkey, 0, nullptr, 0, KEY_WRITE, nullptr, &key, nullptr);
    if (rc != ERROR_SUCCESS) return HRESULT_FROM_WIN32(rc);
    RegSetValueExW(key, nullptr, 0, REG_SZ, reinterpret_cast<const BYTE*>(module_path),
                   static_cast<DWORD>((wcslen(module_path) + 1) * sizeof(wchar_t)));
    const wchar_t* model = L"Both";
    RegSetValueExW(key, L"ThreadingModel", 0, REG_SZ, reinterpret_cast<const BYTE*>(model),
                   static_cast<DWORD>((wcslen(model) + 1) * sizeof(wchar_t)));
    RegCloseKey(key);
    return S_OK;
}

STDAPI DllUnregisterServer() {
    const wchar_t* key_path = L"SOFTWARE\\Classes\\CLSID\\" AIRRELAY_VCAM_CLSID_STR;
    RegDeleteTreeW(HKEY_CURRENT_USER, key_path);
    return S_OK;
}
