// Package membrane 提供 X 的命名共享区。调用者负责 Close。
package membrane

/*
#cgo CFLAGS: -I${SRCDIR}/../include
#cgo LDFLAGS: -lx_membrane
#include <stdlib.h>
#include "x_membrane.h"
*/
import "C"

import (
	"errors"
	"runtime"
	"strings"
	"sync"
	"unsafe"
)

// Segment 可并发使用，使用后请勿复制。
type Segment struct {
	mu   sync.Mutex
	h    *C.xm_segment
	size int
}

func Create(name string, size int) (*Segment, error) {
	if size <= 0 {
		return nil, errors.New("共享区容量无效")
	}
	return connect(name, size, true)
}

func Open(name string, writable bool) (*Segment, error) {
	return connect(name, 0, writable)
}

func connect(name string, size int, writable bool) (*Segment, error) {
	if strings.IndexByte(name, 0) >= 0 {
		return nil, errors.New("共享区名称含空字符")
	}
	key := C.CString(name)
	defer C.free(unsafe.Pointer(key))
	// xm_error 只读取当前操作系统线程上的错误。
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	var h *C.xm_segment
	if size > 0 {
		h = C.xm_create(key, C.size_t(size))
	} else {
		var w C.int
		if writable {
			w = 1
		}
		h = C.xm_open(key, w)
	}
	if h == nil {
		return nil, errors.New(C.GoString(C.xm_error()))
	}
	return &Segment{h: h, size: int(C.xm_size(h))}, nil
}

func (s *Segment) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.h != nil {
		C.xm_close(s.h)
		s.h = nil
	}
	return nil
}

func (s *Segment) Size() int { return s.size }

func (s *Segment) Read(offset int, dst []byte) error  { return s.transfer(offset, dst, false) }
func (s *Segment) Write(offset int, src []byte) error { return s.transfer(offset, src, true) }

func (s *Segment) transfer(offset int, b []byte, write bool) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.h == nil {
		return errors.New("共享区已关闭")
	}
	if offset < 0 || offset > s.size-len(b) {
		return errors.New("共享区越界")
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	p := unsafe.Pointer(unsafe.SliceData(b))
	var status C.int
	if write {
		status = C.xm_write(s.h, C.size_t(offset), p, C.size_t(len(b)))
	} else {
		status = C.xm_read(s.h, C.size_t(offset), p, C.size_t(len(b)))
	}
	if status != 0 {
		return errors.New(C.GoString(C.xm_error()))
	}
	return nil
}
