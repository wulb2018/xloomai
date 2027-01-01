// 循环里给树包一层。和 X 一样，两边放在切片里。
package main

import (
	"fmt"

	"bench/arg"
)

type expr struct {
	value       int64
	left, right []expr
}

func depth(e *expr) int64 {
	if len(e.left) == 0 && len(e.right) == 0 {
		return e.value
	}
	n := int64(1)
	for i := range e.left {
		n += depth(&e.left[i])
	}
	for i := range e.right {
		n += depth(&e.right[i])
	}
	return n
}

func main() {
	n := arg.N()
	e := expr{value: 1}
	for i := int64(0); i < n; i++ {
		e = expr{left: []expr{e}}
	}
	fmt.Println(depth(&e))
}
