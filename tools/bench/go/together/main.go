// 并行：八项同时数素数。
package main

import (
	"fmt"
	"sync"

	"bench/arg"
)

func isPrime(x int64) bool {
	if x < 2 {
		return false
	}
	for d := int64(2); d*d <= x; d++ {
		if x%d == 0 {
			return false
		}
	}
	return true
}

func count(part, n int64) int64 {
	c := int64(0)
	for x := part; x <= n; x += 8 {
		if isPrime(x) {
			c++
		}
	}
	return c
}

func main() {
	n := arg.N()
	var counts [8]int64
	var wg sync.WaitGroup
	for p := range counts {
		wg.Add(1)
		go func() {
			defer wg.Done()
			counts[p] = count(int64(p), n)
		}()
	}
	wg.Wait()
	sum := int64(0)
	for _, c := range counts {
		sum += c
	}
	fmt.Println(sum)
}
