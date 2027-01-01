// 映射里的列表：取出来、加一项、放回去。
package main

import (
	"fmt"

	"bench/arg"
)

func main() {
	n := arg.N()
	usesOf := map[string][]int64{}
	for i := int64(0); i < n; i++ {
		xs := usesOf["main"]
		xs = append(xs, i)
		usesOf["main"] = xs
	}
	all := usesOf["main"]
	sum := int64(0)
	for _, v := range all {
		sum += v
	}
	fmt.Println(len(all), sum)
}
