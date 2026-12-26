run-innertube:
	@echo "Running with innertube >>>"
	cargo run --release -- --innertube

run:
	@echo "Running google auth >>>"
	cargo run --release
