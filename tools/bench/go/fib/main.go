// 递归调用。
package main

import (
	"fmt"

	"bench/arg"
)

func fib(n int64) int64 {
	if n < 2 {
		return n
	}
	return fib(n-1) + fib(n-2)
}

func main() {
	fmt.Println(fib(arg.N()))
}
