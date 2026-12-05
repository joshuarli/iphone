.DEFAULT_GOAL := help

.PHONY: help
help:
	@printf '%s\n' 'make test: run the offline test suite' 'make clean: remove local build outputs'

.PHONY: test
test:
	cargo test --locked

.PHONY: clean
clean:
	@for artifact in ./target; do \
	  if test -L "$$artifact" || { test -e "$$artifact" && ! test -d "$$artifact"; }; then \
	    printf 'make clean: %s must be a local build directory\n' "$$artifact" >&2; exit 1; \
	  fi; \
	done
	rm -rf -- ./target
