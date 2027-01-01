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
	"time"
	"unsafe"
)

// Segment 可并发使用，使用后请勿复制。
type Segment struct {
	mu      sync.Mutex
	h       *C.xm_segment
	size    int
	waiting sync.WaitGroup
}

var errClosed = errors.New("the shared region is closed")

func Create(name string, size int) (*Segment, error) {
	if size <= 0 {
		return nil, errors.New("invalid shared region size")
	}
	return connect(name, size, true)
}

func Open(name string, writable bool) (*Segment, error) {
	return connect(name, 0, writable)
}

func connect(name string, size int, writable bool) (*Segment, error) {
	if strings.IndexByte(name, 0) >= 0 {
		return nil, errors.New("the shared region name has a null character")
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

// Close 会让正在进行的 Wait 返回错误，等它们都返回后再释放共享区。
func (s *Segment) Close() error {
	s.mu.Lock()
	h := s.h
	s.h = nil
	s.mu.Unlock()
	if h != nil {
		C.xm_cancel(h)
		s.waiting.Wait()
		C.xm_close(h)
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
		return errClosed
	}
	if offset < 0 || offset > s.size-len(b) {
		return errors.New("shared region access out of bounds")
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

// Wait 等 offset 处的字节变得和 old 不同。true 是变了，false 是超时。timeout 为负时不限时。
// 开始时已经不同就立刻返回。连续几次写入可能只醒一次，所以应当等一个每次加一的序号。
func (s *Segment) Wait(offset int, old []byte, timeout time.Duration) (bool, error) {
	s.mu.Lock()
	h := s.h
	if h == nil {
		s.mu.Unlock()
		return false, errClosed
	}
	if offset < 0 || offset > s.size-len(old) {
		s.mu.Unlock()
		return false, errors.New("shared region access out of bounds")
	}
	s.waiting.Add(1)
	s.mu.Unlock()
	defer s.waiting.Done()
	ms := int64(-1)
	if timeout >= 0 {
		ms = int64(timeout / time.Millisecond)
		if timeout%time.Millisecond != 0 {
			ms++
		}
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	switch C.xm_wait(h, C.size_t(offset), unsafe.Pointer(unsafe.SliceData(old)), C.size_t(len(old)), C.int64_t(ms)) {
	case 1:
		return true, nil
	case 0:
		return false, nil
	}
	return false, errors.New(C.GoString(C.xm_error()))
}

// Notify 供直接写映射的程序使用。Write 会自动通知。
func (s *Segment) Notify() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.h == nil {
		return errClosed
	}
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	if C.xm_notify(s.h) != 0 {
		return errors.New(C.GoString(C.xm_error()))
	}
	return nil
}
