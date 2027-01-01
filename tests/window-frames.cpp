// Windows SDK observer for the hosted WebView2 course. No monitor capture or image output.
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <dwmapi.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Graphics.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>
#include <algorithm>
#include <condition_variable>
#include <cstdlib>
#include <deque>
#include <iostream>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

using namespace winrt;
using namespace winrt::Windows::Graphics::Capture;
using namespace winrt::Windows::Graphics::DirectX;
using namespace std::chrono_literals;
using Pixels = std::vector<uint32_t>;

void require(bool pass, const char* message) {
    if (!pass) throw std::runtime_error(message);
}

int64_t qpc() {
    LARGE_INTEGER value;
    check_bool(QueryPerformanceCounter(&value));
    return value.QuadPart;
}

struct Sample {
    int64_t timestamp, callback;
    Pixels pixels;
};

struct Capture {
    GraphicsCaptureItem item{nullptr};
    Direct3D11::IDirect3DDevice device{nullptr};
    com_ptr<ID3D11DeviceContext> context;
    com_ptr<ID3D11Texture2D> staging;
    D3D11_BOX box;
    RECT bounds;

    Capture(HWND window, DWORD pid, RECT target) {
        DWORD owner = 0;
        GetWindowThreadProcessId(window, &owner);
        require(owner == pid && pid && IsWindowVisible(window) && !IsIconic(window), "Invalid test window");
        require(GraphicsCaptureSession::IsSupported(), "Windows Graphics Capture unavailable");
        auto factory = get_activation_factory<GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
        check_hresult(factory->CreateForWindow(window, guid_of<GraphicsCaptureItem>(), put_abi(item)));
        check_hresult(DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &bounds, sizeof(bounds)));
        auto size = item.Size();
        require(size.Width == bounds.right - bounds.left && size.Height == bounds.bottom - bounds.top,
                "Capture and DWM bounds differ");
        require(target.left >= bounds.left && target.top >= bounds.top && target.right <= bounds.right &&
                target.bottom <= bounds.bottom && !IsRectEmpty(&target), "Node outside window");
        OffsetRect(&target, -bounds.left, -bounds.top);
        box = {UINT(target.left), UINT(target.top), 0, UINT(target.right), UINT(target.bottom), 1};
        com_ptr<ID3D11Device> d3d;
        check_hresult(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            nullptr, 0, D3D11_SDK_VERSION, d3d.put(), nullptr, context.put()));
        check_hresult(CreateDirect3D11DeviceFromDXGIDevice(d3d.as<IDXGIDevice>().get(),
            reinterpret_cast<::IInspectable**>(put_abi(device))));
        D3D11_TEXTURE2D_DESC desc{};
        desc.Width = box.right - box.left;
        desc.Height = box.bottom - box.top;
        desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
        desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        check_hresult(d3d->CreateTexture2D(&desc, nullptr, staging.put()));
    }

    Pixels crop(Direct3D11CaptureFrame const& frame) {
        auto size = frame.ContentSize();
        require(size.Width == bounds.right - bounds.left && size.Height == bounds.bottom - bounds.top, "Window resized");
        auto access = frame.Surface().as<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess>();
        com_ptr<ID3D11Texture2D> src;
        check_hresult(access->GetInterface(__uuidof(ID3D11Texture2D), src.put_void()));
        context->CopySubresourceRegion(staging.get(), 0, 0, 0, 0, src.get(), 0, &box);
        auto width = box.right - box.left, height = box.bottom - box.top;
        Pixels pixels(width * height);
        D3D11_MAPPED_SUBRESOURCE map;
        check_hresult(context->Map(staging.get(), 0, D3D11_MAP_READ, 0, &map));
        for (UINT y = 0; y < height; ++y)
            memcpy(pixels.data() + width * y, static_cast<BYTE*>(map.pData) + y * map.RowPitch, width * 4);
        context->Unmap(staging.get(), 0);
        return pixels;
    }
};

struct Stream {
    struct Queue {
        std::mutex lock;
        std::condition_variable ready;
        std::deque<std::pair<int64_t, Direct3D11CaptureFrame>> frames;
    };
    std::shared_ptr<Queue> queue = std::make_shared<Queue>();
    Capture& capture;
    Direct3D11CaptureFramePool pool;
    GraphicsCaptureSession session;

    Stream(Capture& source) : capture(source), pool(Direct3D11CaptureFramePool::CreateFreeThreaded(
        source.device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 4, source.item.Size())),
        session(pool.CreateCaptureSession(source.item)) {
        session.IsCursorCaptureEnabled(false);
        pool.FrameArrived([q = queue](auto const& sender, auto const&) {
            auto callback = qpc();
            if (auto frame = sender.TryGetNextFrame()) {
                std::lock_guard guard(q->lock);
                q->frames.emplace_back(callback, frame);
                q->ready.notify_one();
            }
        });
        session.StartCapture();
    }
    ~Stream() { session.Close(); pool.Close(); }

    Sample next() {
        std::unique_lock guard(queue->lock);
        require(queue->ready.wait_for(guard, 5s, [&] { return !queue->frames.empty(); }), "No captured frame");
        auto [callback, frame] = queue->frames.front();
        queue->frames.pop_front();
        guard.unlock();
        return {frame.SystemRelativeTime().count(), callback, capture.crop(frame)};
    }
};

int main(int argc, char** argv) try {
    require(argc == 7 && getenv("RUNNER_ENVIRONMENT") && std::string(getenv("RUNNER_ENVIRONMENT")) == "github-hosted",
            "Expected hosted WebView2 fixture");
    init_apartment();
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    Capture capture(reinterpret_cast<HWND>(std::stoull(argv[1])), std::stoul(argv[2]),
                    {std::stol(argv[3]), std::stol(argv[4]), std::stol(argv[5]), std::stol(argv[6])});
    // Fresh streams also yield independent samples when the desktop is static.
    auto target = Stream(capture).next().pixels;
    require(Stream(capture).next().pixels == target, "Unstable selected node");
    std::cout << "selected" << std::endl;
    std::string line;
    require(bool(std::getline(std::cin, line)), "Missing review selection");
    auto review = Stream(capture).next().pixels;
    if (review == target) {
        std::cout << "stale" << std::endl;
        return 2;
    }
    Stream stream(capture);
    auto previous = stream.next();
    require(previous.pixels == review, "Unstable unselected node");
    std::cout << "armed" << std::endl;
    require(bool(std::getline(std::cin, line)), "Missing UIA start time");
    auto start = std::stoll(line);
    LARGE_INTEGER frequency;
    check_bool(QueryPerformanceFrequency(&frequency));
    // SystemRelativeTime is QPC expressed in 100 ns units, not raw counter ticks.
    auto ticks = [&](int64_t raw) { return raw * (1e7 / frequency.QuadPart); };
    auto baseline = previous.timestamp;
    auto earliest = previous.callback;
    require(earliest <= start && baseline > 0, "Pre-input clock mismatch");
    // Hosted WGC sometimes stamps a frame later than its callback. Keep that skew visible.
    double maxLead = baseline - ticks(earliest);
    while (qpc() - start < frequency.QuadPart * 5) {
        auto frame = stream.next();
        require(frame.timestamp >= previous.timestamp, "Backwards compositor timestamp");
        maxLead = std::max(maxLead, frame.timestamp - ticks(frame.callback));
        if (frame.pixels == target) {
            require(frame.callback > start && frame.timestamp > ticks(start) && frame.timestamp > previous.timestamp,
                    "Stale target time");
            std::cout << "WGC frequency=" << frequency.QuadPart << " start=" << start << " previous=" << previous.timestamp
                      << " frame=" << frame.timestamp << " callback=" << frame.callback
                      << " baseline=" << baseline << " first_callback=" << earliest
                      << " max_lead_ms=" << std::max(0.0, maxLead) / 1e4
                      << " crop=" << capture.box.right - capture.box.left << 'x' << capture.box.bottom - capture.box.top
                      << " stamp_offset_ms=" << (frame.timestamp - ticks(start)) / 1e4
                      << " gap_ms=" << (frame.timestamp - previous.timestamp) / 1e4
                      << " callback_ms=" << (ticks(frame.callback) - ticks(start)) / 1e4 << std::endl;
            return 0;
        }
        previous = std::move(frame);
    }
    throw std::runtime_error("Selected pixels never returned");
} catch (hresult_error const& error) {
    std::cerr << "WGC: " << std::hex << error.code().value << " " << to_string(error.message()) << std::endl;
    return 1;
} catch (std::exception const& error) {
    std::cerr << "WGC: " << error.what() << std::endl;
    return 1;
}
