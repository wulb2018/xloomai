// 1 MB 数据的 FNV-1a 散列（32 位）。Go 有异或，直接用。
package main

import (
	"fmt"

	"bench/arg"
)

func main() {
	n := arg.N()
	var data []byte
	x := int64(1)
	for i := 0; i < 1048576; i++ {
		x = (x*1103515245 + 12345) % 2147483648
		data = append(data, byte(x/65536%256))
	}
	h := uint32(2166136261)
	for i := int64(0); i < n; i++ {
		for _, b := range data {
			h = (h ^ uint32(b)) * 16777619
		}
	}
	fmt.Println(h)
}
