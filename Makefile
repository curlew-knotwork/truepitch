.PHONY: verify fixture fetch-fixture pkg web-pkg serve-harness serve-web test-web

SRC ?=
OUT ?=
SR ?=
URL ?=

verify:
	./scripts/verify-tp07.sh

fixture:
	@if [ -z "$(SRC)" ]; then \
		echo "Usage: make fixture SRC=path/to/audio.(wav|mp3) [OUT=path/to/out.wav] [SR=sample_rate_hz]" >&2; \
		exit 2; \
	fi
	@if [ -n "$(OUT)" ] && [ -n "$(SR)" ]; then \
		./scripts/local-wav-fixture.sh "$(SRC)" "$(OUT)" "$(SR)"; \
	elif [ -n "$(OUT)" ]; then \
		./scripts/local-wav-fixture.sh "$(SRC)" "$(OUT)"; \
	elif [ -n "$(SR)" ]; then \
		./scripts/local-wav-fixture.sh "$(SRC)" "" "$(SR)"; \
	else \
		./scripts/local-wav-fixture.sh "$(SRC)"; \
	fi

fetch-fixture:
	@if [ -z "$(URL)" ]; then \
		echo "Usage: make fetch-fixture URL=<audio-url> [OUT=path/to/out.wav] [SR=sample_rate_hz]" >&2; \
		exit 2; \
	fi
	@if [ -n "$(OUT)" ] && [ -n "$(SR)" ]; then \
		./scripts/wget-wav-fixture.sh "$(URL)" "$(OUT)" "$(SR)"; \
	elif [ -n "$(OUT)" ]; then \
		./scripts/wget-wav-fixture.sh "$(URL)" "$(OUT)"; \
	elif [ -n "$(SR)" ]; then \
		./scripts/wget-wav-fixture.sh "$(URL)" "" "$(SR)"; \
	else \
		./scripts/wget-wav-fixture.sh "$(URL)"; \
	fi

pkg:
	@command -v wasm-bindgen >/dev/null 2>&1 || { \
		echo "Error: wasm-bindgen not found on PATH. Install with: cargo install wasm-bindgen-cli" >&2; \
		exit 2; \
	}
	cargo build -p truepitch-wasm --target wasm32-unknown-unknown --release
	mkdir -p web-harness/pkg
	wasm-bindgen target/wasm32-unknown-unknown/release/truepitch_wasm.wasm \
		--out-dir web-harness/pkg \
		--target web

serve-harness: pkg
	python3 scripts/serve-harness.py 8081

web-pkg:
	@command -v wasm-bindgen >/dev/null 2>&1 || { \
		echo "Error: wasm-bindgen not found on PATH. Install with: cargo install wasm-bindgen-cli" >&2; \
		exit 2; \
	}
	cargo build -p truepitch-wasm --target wasm32-unknown-unknown --release
	mkdir -p web/pkg
	wasm-bindgen target/wasm32-unknown-unknown/release/truepitch_wasm.wasm \
		--out-dir web/pkg \
		--target web

serve-web: web-pkg
	python3 scripts/serve-harness.py --dir web

# Runs the real wasm through the calls the worklet makes (needs Node 20+).
test-web: web-pkg
	node --test web/test/boundary.test.mjs web/test/page.test.mjs
