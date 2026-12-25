#define WIN32_LEAN_AND_MEAN
#include "watch.h"
#include "scope.h"

/* Borrow a dedicated FILE_FLAG_OVERLAPPED directory, never cancel other I/O. */
int x_watch(uint32_t timeout_ms, x_watch_batch *out) {
    if (!out || timeout_ms > 30000) return -1;
    x_watch_scope scope;
    if (!x_watch_current(&scope) || !scope.directory || !scope.cancel ||
        scope.directory == INVALID_HANDLE_VALUE || scope.cancel == INVALID_HANDLE_VALUE) return -2;
    x_watch_batch batch = {0};
    batch.platform = 1;
    OVERLAPPED op = {0};
    DWORD bytes = 0, error = 0;
    DWORD flags = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME |
        FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
    DWORD buffer[1024] = {0};
    op.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!op.hEvent) {
        batch.os_code = GetLastError();
        batch.status = 4;
    } else if (!ReadDirectoryChangesW(scope.directory, buffer, sizeof buffer, FALSE,
                                     flags, NULL, &op, NULL) &&
               (error = GetLastError()) != ERROR_IO_PENDING) {
        batch.os_code = error;
        batch.status = batch.os_code == ERROR_NOTIFY_ENUM_DIR ? 2u : 4u;
    } else {
        HANDLE signals[] = {scope.cancel, op.hEvent};
        DWORD which = WaitForMultipleObjects(2, signals, FALSE, timeout_ms);
        if (which != WAIT_OBJECT_0 + 1) {
            if (which == WAIT_OBJECT_0) batch.status = 3;
            else if (which == WAIT_TIMEOUT) batch.status = 1;
            else {
                batch.os_code = GetLastError();
                batch.status = 4;
            }
            /* Cancellation is a request. Keep the storage live until completion. */
            CancelIoEx(scope.directory, &op);
            GetOverlappedResult(scope.directory, &op, &bytes, TRUE);
        } else if (!GetOverlappedResult(scope.directory, &op, &bytes, TRUE)) {
            batch.os_code = GetLastError();
            batch.status = batch.os_code == ERROR_NOTIFY_ENUM_DIR ? 2u : 4u;
        } else if (!bytes || bytes > sizeof buffer) {
            batch.status = 2;
        } else {
            batch.used = bytes;
            CopyMemory(batch.data, buffer, bytes);
        }
    }
    if (op.hEvent) CloseHandle(op.hEvent);
    *out = batch;
    return 0;
}
