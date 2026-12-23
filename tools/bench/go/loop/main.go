// 整数循环：1 到 n 里哪个数的步数最多。
package main

import (
	"fmt"

	"bench/arg"
)

func steps(x int64) int64 {
	v := x
	count := int64(0)
	for v != 1 {
		if v%2 == 0 {
			v = v / 2
		} else {
			v = v*3 + 1
		}
		count++
	}
	return count
}

func main() {
	n := arg.N()
	best, at := int64(0), int64(0)
	for x := int64(1); x <= n; x++ {
		if s := steps(x); s > best {
			best, at = s, x
		}
	}
	fmt.Println(at, best)
}
