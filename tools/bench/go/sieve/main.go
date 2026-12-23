// 列表读写：筛出素数。
package main

import (
	"fmt"

	"bench/arg"
)

func main() {
	n := arg.N()
	var crossed []bool
	for i := int64(0); i <= n; i++ {
		crossed = append(crossed, false)
	}
	count, last := int64(0), int64(0)
	for i := int64(2); i <= n; i++ {
		if !crossed[i] {
			count++
			last = i
			for j := i * i; j <= n; j += i {
				crossed[j] = true
			}
		}
	}
	fmt.Println(count, last)
}
