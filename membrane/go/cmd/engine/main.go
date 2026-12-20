// 与 spec/examples/perf_tuner.x 配套。回车关闭共享区。
package main

import (
	"bufio"
	"encoding/binary"
	"fmt"
	"math"
	"os"

	"xloomai.com/membrane"
)

func run() error {
	s, err := membrane.Create("x_portal_engine", 36)
	if err != nil {
		return err
	}
	defer s.Close()
	var fps [4]byte
	binary.LittleEndian.PutUint32(fps[:], math.Float32bits(72))
	if err = s.Write(8, fps[:]); err != nil {
		return err
	}
	fmt.Printf("engine ready (%d bytes), press Enter to stop\n", s.Size())
	bufio.NewReader(os.Stdin).ReadString('\n')
	var mode [1]byte
	if err = s.Read(4, mode[:]); err != nil {
		return err
	}
	fmt.Printf("mode=%d\n", mode[0])
	return nil
}
func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
