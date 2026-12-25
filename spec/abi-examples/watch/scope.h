#pragma once
/* Provider-private, never include in the public X declaration. The caller
   lends a fresh directory handle and cancellation signal for this call.
   Borrowed handles must stay valid until all I/O is complete. */
#ifdef _WIN32
#include <windows.h>
typedef struct { HANDLE directory; HANDLE cancel; } x_watch_scope;
#else
typedef struct { int directory; int cancel; } x_watch_scope;
#endif

/* Supplied by the trusted embedding adapter, resolved for this invocation.
   No fallback to a working directory, environment variable or global path. */
int x_watch_current(x_watch_scope *scope);
