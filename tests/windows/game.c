/* Hearth's Windows test game; README.md says what it does. */

#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <mmsystem.h>
#include <xinput.h>
#include <wchar.h>

/* Timers of the window, and how often each fires. */
#define TICK 1
#define TICK_MS 100
#define CONTROLLER 2
#define CONTROLLER_MS 10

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

static WCHAR directory[MAX_PATH];
static WCHAR saves[MAX_PATH];
static BOOL drawn;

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
	PAINTSTRUCT paint;

	switch (message) {
	case WM_PAINT:
		BeginPaint(window, &paint);
		FillRect(paint.hdc, &paint.rcPaint, GetStockObject(WHITE_BRUSH));
		EndPaint(window, &paint);
		if (!drawn) {
			drawn = TRUE;
			append(directory, L"picture");
			SetTimer(window, TICK, TICK_MS, NULL);
			SetTimer(window, CONTROLLER, CONTROLLER_MS, NULL);
			play_tone();
		}
		return 0;
	case WM_TIMER:
		if (wparam == CONTROLLER)
			read_controller();
		else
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
	if (!CreateWindowW(class.lpszClassName, L"Hearth Test", WS_POPUP | WS_VISIBLE, 0, 0, 1280, 720, NULL, NULL,
			instance, NULL))
		return 1;
	while (GetMessageW(&message, NULL, 0, 0) > 0) {
		TranslateMessage(&message);
		DispatchMessageW(&message);
		if (crashes && drawn)
			RaiseException(EXCEPTION_ACCESS_VIOLATION, EXCEPTION_NONCONTINUABLE, 0, NULL);
	}
	return 0;
}
