// 很多小块内存：反复造出一棵树再丢掉。和 X 一样，两边放在切片里。
package main

import (
	"fmt"

	"bench/arg"
)

type tree struct {
	kids []tree
}

func build(depth int) tree {
	if depth == 0 {
		return tree{}
	}
	return tree{[]tree{build(depth - 1), build(depth - 1)}}
}

func size(t tree) int64 {
	n := int64(1)
	for _, k := range t.kids {
		n += size(k)
	}
	return n
}

func main() {
	n := arg.N()
	total := int64(0)
	for i := int64(0); i < n; i++ {
		total += size(build(12))
	}
	fmt.Println(total)
}
