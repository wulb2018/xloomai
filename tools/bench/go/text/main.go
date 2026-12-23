// 字符串：拼出一份表格，再拆开算一遍。
package main

import (
	"fmt"
	"strconv"
	"strings"

	"bench/arg"
)

func main() {
	n := arg.N()
	var b strings.Builder
	for i := int64(0); i < n; i++ {
		b.WriteString(strconv.FormatInt(i, 10))
		b.WriteString(",name")
		b.WriteString(strconv.FormatInt(i%97, 10))
		b.WriteString(",")
		b.WriteString(strconv.FormatInt(i*3, 10))
		b.WriteString("\n")
	}
	table := b.String()
	var s0, s1, s2 int64
	for _, line := range strings.Split(table, "\n") {
		if line == "" {
			continue
		}
		parts := strings.Split(line, ",")
		v, _ := strconv.ParseInt(parts[0], 10, 64)
		s0 += v
		s1 += int64(len(parts[1]))
		v, _ = strconv.ParseInt(parts[2], 10, 64)
		s2 += v
	}
	fmt.Println(len(table), s0, s1, s2)
}
