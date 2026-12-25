// Minimal ASTAROT protocol 2 plugin template in Go (standard library only).
// Build:
//   Linux:   go build -o go_prefix .
//   Windows: go build -o go_prefix.exe .
package main

import (
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
)

type requestFrame struct {
	Text   string         `json:"text"`
	Node   string         `json:"node"`
	Params map[string]any `json:"params"`
}

type responseFrame struct {
	Text string `json:"text"`
}

func applyDictionary(text string) string {
	filesDir := os.Getenv("ASTAROT_PLUGIN_FILES_DIR")
	if filesDir == "" {
		return text
	}
	raw, err := os.ReadFile(filepath.Join(filesDir, "data", "dict.tsv"))
	if err != nil {
		return text
	}
	for _, line := range strings.Split(string(raw), "\n") {
		line = strings.TrimRight(line, "\r")
		from, to, ok := strings.Cut(line, "\t")
		if ok && from != "" {
			text = strings.ReplaceAll(text, from, to)
		}
	}
	return text
}

func main() {
	raw, err := io.ReadAll(io.LimitReader(os.Stdin, 65537))
	if err != nil || len(raw) > 65536 {
		os.Exit(1)
	}
	var req requestFrame
	if err := json.Unmarshal(raw, &req); err != nil {
		os.Exit(1)
	}

	prefix := "[TAG] "
	repeat := 1
	uppercase := false
	position := "start"

	if req.Params != nil {
		if v, ok := req.Params["prefix"].(string); ok {
			prefix = v
		}
		if v, ok := req.Params["repeat"].(float64); ok {
			n := int(v)
			if n >= 1 && n <= 3 {
				repeat = n
			}
		}
		if v, ok := req.Params["uppercase"].(bool); ok {
			uppercase = v
		}
		if v, ok := req.Params["position"].(string); ok && (v == "start" || v == "end") {
			position = v
		}
	}

	body := applyDictionary(req.Text)
	if uppercase {
		body = strings.ToUpper(body)
	}
	tag := strings.Repeat(prefix, repeat)
	out := tag + body
	if position == "end" {
		out = body + tag
	}

	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(responseFrame{Text: out}); err != nil {
		os.Exit(1)
	}
}
