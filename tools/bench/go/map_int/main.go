// 整数做键的表：一半是插入，一半是查找。
package main

import (
	"fmt"

	"bench/arg"
)

func main() {
	n := arg.N()
	m := map[int64]int64{}
	x := int64(1)
	for i := int64(0); i < n; i++ {
		x = (x*1103515245 + 12345) % 2147483648
		m[x%(n*2)] = i
	}
	hits, sum := int64(0), int64(0)
	for i := int64(0); i < n; i++ {
		x = (x*1103515245 + 12345) % 2147483648
		if v, ok := m[x%(n*2)]; ok {
			hits++
			sum += v
		}
	}
	fmt.Println(len(m), hits, sum)
}
