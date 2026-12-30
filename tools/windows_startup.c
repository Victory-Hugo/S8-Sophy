/* Test helper. Capture only the client of the Sophy process launched here.
   No desktop capture, global input events, hooks or debugging port. */
#define _WIN32_WINNT 0x0A00
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define W 432
#define H 270
#define FRAME_BYTES (W * H * 4)
#define MAX_FRAMES 192

static DWORD owner;
static HWND target;
static LARGE_INTEGER base, hz;

static double now(void) {
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return 1000.0 * (double)(t.QuadPart - base.QuadPart) / (double)hz.QuadPart;
}

static BOOL owned(HWND h) {
    DWORD pid = 0;
    return GetWindowThreadProcessId(h, &pid) && pid == owner;
}

static BOOL CALLBACK own_window(HWND h, LPARAM unused) {
    (void)unused;
    if (!owned(h)) return TRUE;
    wchar_t title[64] = {0};
    RECT rect;
    GetWindowTextW(h, title, 64);
    if (wcscmp(title, L"Sophy") != 0 || !GetClientRect(h, &rect) ||
        rect.right < 300 || rect.bottom < 200) return TRUE;
    target = h;
    return FALSE;
}

static HBITMAP surface(HDC dc, int width, int height, void **bits) {
    BITMAPINFO b = {0};
    b.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    b.bmiHeader.biWidth = width;
    b.bmiHeader.biHeight = -height; /* top down */
    b.bmiHeader.biPlanes = 1;
    b.bmiHeader.biBitCount = 32;
    return CreateDIBSection(dc, &b, DIB_RGB_COLORS, bits, NULL, 0);
}

int wmain(int argc, wchar_t **argv) {
    if (argc != 3) return 2;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HANDLE file = CreateFileW(argv[2], GENERIC_WRITE, 0, NULL, CREATE_NEW,
                              FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) return 3;
    HDC full = CreateCompatibleDC(NULL), thumb = CreateCompatibleDC(NULL);
    void *pixels = NULL;
    HBITMAP small = surface(thumb, W, H, &pixels);
    if (!full || !thumb || !small || !pixels || !SelectObject(thumb, small) ||
        !SetStretchBltMode(thumb, COLORONCOLOR)) return 4;
    /* Defer disk writes so WSL filesystem latency does not affect sampling. */
    unsigned char *storage = malloc((size_t)FRAME_BYTES * MAX_FRAMES);
    if (!storage) return 5;
    STARTUPINFOW si = {0};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi = {0};
    QueryPerformanceFrequency(&hz);
    QueryPerformanceCounter(&base);
    if (!CreateProcessW(argv[1], NULL, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi))
        return 6;
    owner = pi.dwProcessId;
    CloseHandle(pi.hThread);
    int count = 0, sw = 0, sh = 0;
    double formed = -1, visible = -1;
    HBITMAP image = NULL;
    while (now() < 12000 && count < MAX_FRAMES) {
        if (WaitForSingleObject(pi.hProcess, 0) != WAIT_TIMEOUT) break;
        if (!target) EnumWindows(own_window, 0);
        if (!target) {
            Sleep(2);
            continue;
        }
        if (!owned(target)) break;
        if (formed < 0) formed = now();
        if (!IsWindowVisible(target)) {
            Sleep(2);
            continue;
        }
        if (visible < 0) visible = now();
        RECT rect;
        if (!GetClientRect(target, &rect) || rect.right < 1 || rect.bottom < 1) break;
        if (sw != rect.right || sh != rect.bottom) {
            sw = rect.right;
            sh = rect.bottom;
            if ((size_t)sw * sh > 24000000) break;
            void *unused = NULL;
            HBITMAP next = surface(full, sw, sh, &unused);
            if (!next || !SelectObject(full, next)) break;
            if (image) DeleteObject(image);
            image = next;
        }
        double t0 = now();
        if (!PrintWindow(target, full, PW_CLIENTONLY | PW_RENDERFULLCONTENT) ||
            !StretchBlt(thumb, 0, 0, W, H, full, 0, 0, sw, sh, SRCCOPY) ||
            !GdiFlush()) break;
        double t1 = now();
        memcpy(storage + (size_t)count * FRAME_BYTES, pixels, FRAME_BYTES);
        printf("%d %.3f %.3f %d %d\n", count, t0, t1, sw, sh);
        count++;
        if (t1 - visible > 2700) break;
        /* Cap the sampling rate to keep the memory bound even on a fast GPU. */
        double rest = 16.0 - (now() - t0);
        Sleep(rest > 6 ? (DWORD)(rest + 1) : 6);
    }
    if (target && owned(target)) PostMessageW(target, WM_CLOSE, 0, 0);
    if (WaitForSingleObject(pi.hProcess, 5000) != WAIT_OBJECT_0) {
        TerminateProcess(pi.hProcess, 125);
        WaitForSingleObject(pi.hProcess, 2000);
    }
    DWORD exit_code = 125;
    GetExitCodeProcess(pi.hProcess, &exit_code);
    CloseHandle(pi.hProcess);
    printf("window %.3f %.3f %d %lu\n", formed, visible, count, exit_code);
    DWORD written = 0, bytes = (DWORD)count * FRAME_BYTES;
    if (!WriteFile(file, storage, bytes, &written, NULL) || written != bytes) return 8;
    CloseHandle(file);
    free(storage);
    DeleteDC(full);
    DeleteDC(thumb);
    if (image) DeleteObject(image);
    DeleteObject(small);
    return exit_code || count < 3 ? 9 : 0;
}
