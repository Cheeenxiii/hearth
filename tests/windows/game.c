/* Hearth's Windows test game; README.md says what it does. */

#define COBJMACROS

#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <mmsystem.h>
#include <xinput.h>
#include <wchar.h>

/* Timers of the window, and how often each fires. */
#define TICK 1
#define TICK_MS 100
#define CONTROLLER 2
#define CONTROLLER_MS 10

#define WIDTH 1280
#define HEIGHT 720

/* A tone of 440 Hz: a square wave of 109 samples, over about a second. */
#define SAMPLE_RATE 48000
#define CYCLE_SAMPLES 109
#define CYCLES 440
#define LOUDNESS 4000

#pragma pack(push, 1)
static struct {
	char riff[4];
	DWORD size;
	char wave[4];
	char format_id[4];
	DWORD format_size;
	WORD format;
	WORD channels;
	DWORD rate;
	DWORD byte_rate;
	WORD block_size;
	WORD bits;
	char data_id[4];
	DWORD data_size;
	short samples[CYCLES * CYCLE_SAMPLES];
} tone = {
	.riff = {'R', 'I', 'F', 'F'},
	.size = sizeof(tone) - 8,
	.wave = {'W', 'A', 'V', 'E'},
	.format_id = {'f', 'm', 't', ' '},
	.format_size = 16,
	.format = 1,
	.channels = 1,
	.rate = SAMPLE_RATE,
	.byte_rate = SAMPLE_RATE * sizeof(short),
	.block_size = sizeof(short),
	.bits = 16,
	.data_id = {'d', 'a', 't', 'a'},
	.data_size = sizeof(tone.samples),
};
#pragma pack(pop)

/* One white triangle that covers the whole picture. */
static const char shaders[] =
	"float4 corner(uint index : SV_VertexID) : SV_Position\n"
	"{\n"
	"	return float4(index == 2 ? 3 : -1, index == 1 ? 3 : -1, 0, 1);\n"
	"}\n"
	"float4 colour() : SV_Target\n"
	"{\n"
	"	return 1;\n"
	"}\n";

static WCHAR directory[MAX_PATH];
static WCHAR saves[MAX_PATH];
static IDXGISwapChain *swap_chain;
static ID3D11DeviceContext *context;
static ID3D11RenderTargetView *target;

static void check(HRESULT result)
{
	if (FAILED(result))
		ExitProcess(1);
}

static void append(const WCHAR *folder, const WCHAR *name)
{
	WCHAR path[2 * MAX_PATH];
	DWORD written;
	HANDLE file;

	_snwprintf(path, ARRAYSIZE(path), L"%ls\\%ls", folder, name);
	file = CreateFileW(path, FILE_APPEND_DATA, FILE_SHARE_READ, NULL, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
	if (file == INVALID_HANDLE_VALUE)
		ExitProcess(1);
	WriteFile(file, ".", 1, &written, NULL);
	CloseHandle(file);
}

/* Whether a datagram sent to the local address comes back. */
static BOOL loopback_works(void)
{
	struct sockaddr_in address = { .sin_family = AF_INET };
	int length = sizeof(address);
	DWORD timeout_ms = 2000;
	char received = 0;
	WSADATA data;
	SOCKET sock;

	if (WSAStartup(MAKEWORD(2, 2), &data) != 0)
		return FALSE;
	address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	sock = socket(AF_INET, SOCK_DGRAM, 0);
	if (sock == INVALID_SOCKET)
		return FALSE;
	setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, (const char *)&timeout_ms, sizeof(timeout_ms));
	return bind(sock, (struct sockaddr *)&address, sizeof(address)) == 0
		&& getsockname(sock, (struct sockaddr *)&address, &length) == 0
		&& sendto(sock, "h", 1, 0, (struct sockaddr *)&address, length) == 1
		&& recv(sock, &received, 1, 0) == 1
		&& received == 'h';
}

static void play_tone(void)
{
	size_t i;

	for (i = 0; i < ARRAYSIZE(tone.samples); i++)
		tone.samples[i] = i % CYCLE_SAMPLES < CYCLE_SAMPLES / 2 ? LOUDNESS : -LOUDNESS;
	PlaySoundW((const WCHAR *)&tone, NULL, SND_MEMORY | SND_ASYNC | SND_LOOP);
}

static ID3DBlob *compile(const char *function, const char *model)
{
	ID3DBlob *code;

	check(D3DCompile(shaders, sizeof(shaders) - 1, NULL, NULL, NULL, function, model, 0, 0, &code, NULL));
	return code;
}

/* Has Direct3D draw in the window. */
static void start_drawing(HWND window)
{
	const D3D_FEATURE_LEVEL level = D3D_FEATURE_LEVEL_11_0;
	const D3D11_VIEWPORT viewport = { .Width = WIDTH, .Height = HEIGHT, .MaxDepth = 1 };
	DXGI_SWAP_CHAIN_DESC description = {
		.BufferDesc = { .Width = WIDTH, .Height = HEIGHT, .Format = DXGI_FORMAT_R8G8B8A8_UNORM },
		.SampleDesc = { .Count = 1 },
		.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
		.BufferCount = 2,
		.OutputWindow = window,
		.Windowed = TRUE,
		.SwapEffect = DXGI_SWAP_EFFECT_DISCARD,
	};
	ID3D11VertexShader *corners;
	ID3D11PixelShader *colours;
	ID3D11Texture2D *picture;
	ID3D11Device *device;
	ID3DBlob *code;

	check(D3D11CreateDeviceAndSwapChain(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, &level, 1, D3D11_SDK_VERSION,
			&description, &swap_chain, &device, NULL, &context));
	check(IDXGISwapChain_GetBuffer(swap_chain, 0, &IID_ID3D11Texture2D, (void **)&picture));
	check(ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)picture, NULL, &target));
	code = compile("corner", "vs_5_0");
	check(ID3D11Device_CreateVertexShader(device, ID3D10Blob_GetBufferPointer(code), ID3D10Blob_GetBufferSize(code),
			NULL, &corners));
	code = compile("colour", "ps_5_0");
	check(ID3D11Device_CreatePixelShader(device, ID3D10Blob_GetBufferPointer(code), ID3D10Blob_GetBufferSize(code),
			NULL, &colours));
	ID3D11DeviceContext_IASetPrimitiveTopology(context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
	ID3D11DeviceContext_VSSetShader(context, corners, NULL, 0);
	ID3D11DeviceContext_PSSetShader(context, colours, NULL, 0);
	ID3D11DeviceContext_RSSetViewports(context, 1, &viewport);
}

/* Black, unless the shaders run. */
static void draw(void)
{
	const FLOAT black[4] = { 0, 0, 0, 1 };

	ID3D11DeviceContext_ClearRenderTargetView(context, target, black);
	ID3D11DeviceContext_OMSetRenderTargets(context, 1, &target, NULL);
	ID3D11DeviceContext_Draw(context, 3, 0);
	/* Without waiting for the screen, which shows nothing of a game that no shell puts in front. */
	check(IDXGISwapChain_Present(swap_chain, 0, 0));
}

/* Counts the buttons of the first controller as they go down. */
static void read_controller(void)
{
	static WORD held;
	XINPUT_STATE state;
	WORD pressed;

	if (XInputGetState(0, &state) != ERROR_SUCCESS)
		return;
	for (pressed = state.Gamepad.wButtons & ~held; pressed; pressed &= pressed - 1)
		append(saves, L"presses");
	held = state.Gamepad.wButtons;
}

static LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
	switch (message) {
	case WM_TIMER:
		if (wparam == CONTROLLER) {
			read_controller();
			return 0;
		}
		draw();
		append(saves, L"played");
		return 0;
	case WM_DESTROY:
		PostQuitMessage(0);
		return 0;
	default:
		return DefWindowProcW(window, message, wparam, lparam);
	}
}

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE previous, PWSTR arguments, int show)
{
	WNDCLASSW class = {
		.lpfnWndProc = window_proc,
		.hInstance = instance,
		.hCursor = LoadCursorW(NULL, IDC_ARROW),
		.lpszClassName = L"hearth-test",
	};
	WCHAR *name;
	HWND window;
	BOOL crashes;
	MSG message;

	(void)previous;
	(void)arguments;
	(void)show;
	GetModuleFileNameW(NULL, directory, ARRAYSIZE(directory));
	name = wcsrchr(directory, L'\\');
	crashes = _wcsicmp(name, L"\\crash.exe") == 0;
	*name = L'\0';
	ExpandEnvironmentStringsW(L"%APPDATA%\\Hearth Test", saves, ARRAYSIZE(saves));
	CreateDirectoryW(saves, NULL);
	if (loopback_works())
		append(saves, L"loopback");

	RegisterClassW(&class);
	window = CreateWindowW(class.lpszClassName, L"Hearth Test", WS_POPUP | WS_VISIBLE, 0, 0, WIDTH, HEIGHT, NULL,
			NULL, instance, NULL);
	if (!window)
		return 1;
	start_drawing(window);
	draw();
	append(directory, L"picture");
	if (crashes)
		RaiseException(EXCEPTION_ACCESS_VIOLATION, EXCEPTION_NONCONTINUABLE, 0, NULL);
	play_tone();
	SetTimer(window, TICK, TICK_MS, NULL);
	SetTimer(window, CONTROLLER, CONTROLLER_MS, NULL);
	while (GetMessageW(&message, NULL, 0, 0) > 0) {
		TranslateMessage(&message);
		DispatchMessageW(&message);
	}
	return 0;
}
