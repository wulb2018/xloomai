// 文字做键的表：数每个词出现几次。
package main

import (
	"fmt"

	"bench/arg"
)

func main() {
	n := arg.N()
	var words []string
	for i := 0; i < 1000; i++ {
		words = append(words, fmt.Sprintf("word%d", i*7919))
	}
	m := map[string]int64{}
	x := int64(1)
	for i := int64(0); i < n; i++ {
		x = (x*1103515245 + 12345) % 2147483648
		w := words[x/65536%1000]
		m[w] = m[w] + 1
	}
	most := int64(0)
	for _, v := range m {
		if v > most {
			most = v
		}
	}
	fmt.Println(len(m), most)
}
