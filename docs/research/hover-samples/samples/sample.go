package main

import (
	"fmt"
	"strings"
)

// Greet returns a greeting for name.
//
// It trims spaces first. For example:
//
//	Greet(" Ada ") // "Hello, Ada"
//
// See [strings.TrimSpace] for what counts as space.
func Greet(name string) string {
	return "Hello, " + strings.TrimSpace(name)
}

func main() {
	fmt.Println(Greet("x"))
	_ = strings.Split("a,b", ",")
}
