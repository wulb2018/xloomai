// Package arg 读命令行里的 n。
package arg

import (
	"os"
	"strconv"
)

func N() int64 {
	n, err := strconv.ParseInt(os.Args[1], 10, 64)
	if err != nil {
		panic(err)
	}
	return n
}
