// 排序：整数，再按字段排记录（相等的保持先后）。
package main

import (
	"cmp"
	"fmt"
	"slices"

	"bench/arg"
)

type item struct {
	key, id int64
}

func main() {
	n := arg.N()
	var xs []int64
	var items []item
	x := int64(1)
	for i := int64(0); i < n; i++ {
		x = (x*1103515245 + 12345) % 2147483648
		xs = append(xs, x)
		items = append(items, item{x % 1000, i})
	}
	slices.Sort(xs)
	a := int64(0)
	for _, v := range xs {
		a = (a*31 + v) % 1000000007
	}
	slices.SortStableFunc(items, func(p, q item) int { return cmp.Compare(p.key, q.key) })
	b := int64(0)
	for _, v := range items {
		b = (b*31 + v.id) % 1000000007
	}
	fmt.Println(a, b)
}
