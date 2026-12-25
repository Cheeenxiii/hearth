/* The question of the installer of "Hearth Asking"; README.md says what it does. */

#include <windows.h>
#include <msi.h>
#include <wchar.h>

#define WORD_WANTED L"gas"
#define WIDTH 1000
#define HEIGHT 600

enum { WORD_FIELD = 1, INSTALL_BUTTON };

static BOOL answered;

static void add(HWND window, PCWSTR class, PCWSTR text, DWORD style, RECT place, int id)
{
	HWND control = CreateWindowW(class, text, WS_CHILD | WS_VISIBLE | style, place.left, place.top,
			place.right - place.left, place.bottom - place.top, window, (HMENU)(INT_PTR)id, NULL, NULL);
	SendMessageW(control, WM_SETFONT, (WPARAM)GetStockObject(DEFAULT_GUI_FONT), TRUE);
}

static void word_changed(HWND window)
{
	WCHAR word[16];

	GetDlgItemTextW(window, WORD_FIELD, word, ARRAYSIZE(word));
	EnableWindow(GetDlgItem(window, INSTALL_BUTTON), wcscmp(word, WORD_WANTED) == 0);
}

static LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
	switch (message) {
	case WM_CREATE:
		add(window, L"STATIC", L"Type the word " WORD_WANTED L", then choose Install.", 0,
				(RECT){20, 20, WIDTH - 20, 40}, 0);
		add(window, L"EDIT", L"", WS_BORDER, (RECT){20, 50, WIDTH - 20, 75}, WORD_FIELD);
		/* The pointer starts in the middle of the screen: the button is at its right. */
		add(window, L"BUTTON", L"Install", WS_DISABLED,
				(RECT){WIDTH / 2 + 40, 100, WIDTH - 20, HEIGHT - 60}, INSTALL_BUTTON);
		return 0;
	case WM_SETFOCUS:
		SetFocus(GetDlgItem(window, WORD_FIELD));
		return 0;
	case WM_COMMAND:
		if (LOWORD(wparam) == WORD_FIELD && HIWORD(wparam) == EN_CHANGE)
			word_changed(window);
		if (LOWORD(wparam) == INSTALL_BUTTON && HIWORD(wparam) == BN_CLICKED) {
			answered = TRUE;
			DestroyWindow(window);
		}
		return 0;
	case WM_DESTROY:
		PostQuitMessage(0);
		return 0;
	default:
		return DefWindowProcW(window, message, wparam, lparam);
	}
}

/* The custom action of asking.wxs: the installation stops unless the question is answered. */
__declspec(dllexport) UINT WINAPI Ask(MSIHANDLE installation)
{
	WNDCLASSW class = {
		.lpfnWndProc = window_proc,
		.hInstance = GetModuleHandleW(NULL),
		.hCursor = LoadCursorW(NULL, IDC_ARROW),
		.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1),
		.lpszClassName = L"hearth-question",
	};
	HWND window;
	MSG message;

	(void)installation;
	RegisterClassW(&class);
	window = CreateWindowW(class.lpszClassName, L"Hearth Asking", WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
			(GetSystemMetrics(SM_CXSCREEN) - WIDTH) / 2, (GetSystemMetrics(SM_CYSCREEN) - HEIGHT) / 2,
			WIDTH, HEIGHT, NULL, NULL, class.hInstance, NULL);
	if (!window)
		return ERROR_INSTALL_FAILURE;
	while (GetMessageW(&message, NULL, 0, 0) > 0) {
		TranslateMessage(&message);
		DispatchMessageW(&message);
	}
	return answered ? ERROR_SUCCESS : ERROR_INSTALL_USEREXIT;
}
