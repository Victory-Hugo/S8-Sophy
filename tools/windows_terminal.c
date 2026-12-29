/* Validation only. Pass the parent's byte streams through a fresh Windows
 * pseudoconsole so crossterm exercises its Win32 input and screen backends.
 * No connection is made to the user's interactive console. */
#define _WIN32_WINNT 0x0A00
#define NTDDI_VERSION 0x0A000006
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

struct link { HANDLE from, to; };
static DWORD WINAPI pump(void *arg) {
    const struct link *s = arg;
    unsigned char buf[32768];
    DWORD n, offset, sent;
    while (ReadFile(s->from,buf,sizeof(buf),&n,NULL) && n) {
        for (offset=0;offset<n;offset+=sent)
            if (!WriteFile(s->to,buf+offset,n-offset,&sent,NULL) || !sent)
                return 1;
    }
    return 0;
}
static int failure(const char *message) {
    fprintf(stderr,"%s (%lu)\n",message,(unsigned long)GetLastError());
    return 125;
}
int wmain(int argc, wchar_t **argv) {
    if (argc<3 || wcscmp(argv[2],L"tui")!=0) return 2;
    HANDLE child_in,child_out;
    struct link input={GetStdHandle(STD_INPUT_HANDLE),NULL};
    struct link output={NULL,GetStdHandle(STD_OUTPUT_HANDLE)};
    if (!CreatePipe(&child_in,&input.to,NULL,0) || !CreatePipe(&output.from,&child_out,NULL,0))
        return failure("create terminal pipes");
    HPCON console;
    COORD size={134,39};
    HRESULT result = CreatePseudoConsole(size,child_in,child_out,0,&console);
    if (FAILED(result)) return failure("create pseudoconsole");
    CloseHandle(child_in);
    CloseHandle(child_out);
    HANDLE reader=CreateThread(NULL,0,pump,&output,0,NULL);
    HANDLE writer=CreateThread(NULL,0,pump,&input,0,NULL);
    if (!reader || !writer) return failure("start terminal streams");
    SIZE_T bytes=0;
    STARTUPINFOEXW si={0};
    si.StartupInfo.cb=sizeof(si);
    InitializeProcThreadAttributeList(NULL,1,0,&bytes);
    si.lpAttributeList=HeapAlloc(GetProcessHeap(),0,bytes);
    if (!si.lpAttributeList ||
        !InitializeProcThreadAttributeList(si.lpAttributeList,1,0,&bytes) ||
        !UpdateProcThreadAttribute(si.lpAttributeList,0,PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                                   console,sizeof(console),NULL,NULL))
        return failure("configure terminal");
    /* Keep the original Windows quoting of all arguments beyond this host. */
    wchar_t *args=GetCommandLineW();
    int quoted=0;
    while (*args && (quoted || (*args!=L' ' && *args!=L'\t'))) {
        if (*args==L'"') quoted=!quoted;
        ++args;
    }
    while (*args==L' ' || *args==L'\t') ++args;
    PROCESS_INFORMATION proc={0};
    /* WSL starts this host with redirected standard streams. Do not let
       implicit Win32 standard-handle propagation bypass the pseudoconsole. */
    HANDLE log=GetStdHandle(STD_ERROR_HANDLE);
    SetStdHandle(STD_INPUT_HANDLE,NULL);
    SetStdHandle(STD_OUTPUT_HANDLE,NULL);
    SetStdHandle(STD_ERROR_HANDLE,NULL);
    BOOL created=CreateProcessW(argv[1],args,NULL,NULL,FALSE,EXTENDED_STARTUPINFO_PRESENT,
                                NULL,NULL,&si.StartupInfo,&proc);
    SetStdHandle(STD_INPUT_HANDLE,input.from);
    SetStdHandle(STD_OUTPUT_HANDLE,output.to);
    SetStdHandle(STD_ERROR_HANDLE,log);
    if (!created)
        return failure("start Sophy terminal");
    DeleteProcThreadAttributeList(si.lpAttributeList);
    HeapFree(GetProcessHeap(),0,si.lpAttributeList);
    CloseHandle(proc.hThread);
    DWORD code=125;
    if (WaitForSingleObject(proc.hProcess,90000)==WAIT_OBJECT_0)
        GetExitCodeProcess(proc.hProcess,&code);
    CloseHandle(proc.hProcess);
    ClosePseudoConsole(console);
    WaitForSingleObject(reader,3000);
    CloseHandle(reader);
    CloseHandle(writer);
    return (int)code;
}
