// JSON：编码成文字，再解码回来。
package main

import (
	"bytes"
	"encoding/json"
	"fmt"

	"bench/arg"
)

type item struct {
	ID    int64    `json:"id"`
	Name  string   `json:"name"`
	Price float64  `json:"price"`
	Tags  []string `json:"tags"`
	Note  *string  `json:"note"`
}

func main() {
	n := arg.N()
	var items []item
	for i := int64(0); i < n; i++ {
		var note *string
		if i%3 == 0 {
			s := fmt.Sprintf("第 %d 条的“备注”\n", i)
			note = &s
		}
		items = append(items, item{i, fmt.Sprintf("item %d", i), float64(i%1000) / 4, []string{"a", fmt.Sprintf("b%d", i%10)}, note})
	}
	var out bytes.Buffer
	enc := json.NewEncoder(&out)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(items); err != nil {
		panic(err)
	}
	var back []item
	if err := json.Unmarshal(out.Bytes(), &back); err != nil {
		panic(err)
	}
	ids, prices := int64(0), 0.0
	for _, it := range back {
		ids += it.ID
		prices += it.Price
	}
	// 文字的长度不比：整数值的小数，X 写成 1.0，Go 写成 1。
	fmt.Printf("%d %d %.1f\n", len(back), ids, prices)
}
