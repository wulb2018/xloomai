// 线与线之间的调用：对应 Go 的两个 goroutine 用通道一问一答。
package main

import (
	"fmt"

	"bench/arg"
)

type request struct {
	amount int64
	reply  chan int64
}

func provider(in <-chan request) {
	total := int64(0)
	for r := range in {
		total = (total + r.amount) % 1000000007
		r.reply <- total
	}
}

func main() {
	n := arg.N()
	in := make(chan request)
	go provider(in)
	reply := make(chan int64)
	last := int64(0)
	for i := int64(0); i < n; i++ {
		in <- request{i, reply}
		last = <-reply
	}
	fmt.Println(last)
}
