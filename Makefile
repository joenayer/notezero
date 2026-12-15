.PHONY: test clippy clippy-win fmt-check build-win guardrails verify clean

test:
	cargo test --all-targets

clippy:
	cargo clippy --all-targets -- -D warnings

clippy-win:
	cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings

fmt-check:
	cargo fmt --all -- --check

build-win:
	cargo build --release --target x86_64-pc-windows-gnu

guardrails:
	python3 scripts/verify_guardrails.py

verify: fmt-check test clippy clippy-win guardrails build-win

clean:
	cargo clean
