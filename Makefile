.DEFAULT_GOAL := all

.PHONY: all setup check release-check validate validate-pending native-contract native-contract-pending test security candidate install-smoke markdown commits release-plan new-skill

COVERAGE_MINIMUM ?= 90
CARGO ?= cargo
LLVM_COV := $(CURDIR)/build/tools/llvm-cov-0.9.4/bin/cargo-llvm-cov
CARGO_ZIGBUILD := $(CURDIR)/build/tools/zigbuild-0.24.1/bin/cargo-zigbuild
CARGO_AUDIT := $(CURDIR)/build/tools/audit-0.23.0/bin/cargo-audit
VENV ?= .venv
BOOTSTRAP_PYTHON ?= python3.14
PYTHON ?= $(if $(wildcard $(VENV)/bin/python),$(VENV)/bin/python,$(BOOTSTRAP_PYTHON))
CODEX ?= $(if $(wildcard node_modules/.bin/codex),$(CURDIR)/node_modules/.bin/codex,codex)
DETECT_SECRETS ?= $(if $(wildcard $(VENV)/bin/detect-secrets),$(CURDIR)/$(VENV)/bin/detect-secrets,detect-secrets)

override NEW_SKILL_NAME := $(value NAME)
override NEW_SKILL_DESCRIPTION := $(value DESCRIPTION)
override NEW_SKILL_DISPLAY_NAME := $(value DISPLAY_NAME)
override NEW_SKILL_SHORT_DESCRIPTION := $(value SHORT_DESCRIPTION)
override NEW_SKILL_CATEGORY := $(value CATEGORY)
override NEW_SKILL_CAPABILITY := $(value CAPABILITY)
override NEW_SKILL_DEFAULT_PROMPT := $(value DEFAULT_PROMPT)
export NEW_SKILL_NAME NEW_SKILL_DESCRIPTION NEW_SKILL_DISPLAY_NAME
export NEW_SKILL_SHORT_DESCRIPTION NEW_SKILL_CATEGORY NEW_SKILL_CAPABILITY
export NEW_SKILL_DEFAULT_PROMPT

all: check

setup:
	$(BOOTSTRAP_PYTHON) -m venv $(VENV)
	$(VENV)/bin/python -m pip install --disable-pip-version-check -r requirements-ci.txt
	npm ci --ignore-scripts

check: server-check validate-pending native-contract-pending test security candidate markdown

release-check: server-check validate native-contract test security install-smoke markdown

validate:
	$(PYTHON) scripts/validate.py

validate-pending:
	$(PYTHON) scripts/validate.py --allow-pending-publish

native-contract:
	$(PYTHON) scripts/validate_plugin_contract.py

native-contract-pending:
	$(PYTHON) scripts/validate_plugin_contract.py --allow-pending-publish

test:
	COVERAGE_FILE="$(CURDIR)/.coverage" $(PYTHON) -m coverage erase
	COVERAGE_ACTIVE=1 COVERAGE_FILE="$(CURDIR)/.coverage" $(PYTHON) -m coverage run --parallel-mode --branch --source=scripts -m unittest discover -s tests -v
	COVERAGE_FILE="$(CURDIR)/.coverage" $(PYTHON) -m coverage combine
	COVERAGE_FILE="$(CURDIR)/.coverage" $(PYTHON) -m coverage report --fail-under=$(COVERAGE_MINIMUM)

security: dependency-audit
	$(PYTHON) scripts/check_secrets.py --scanner "$(DETECT_SECRETS)"

candidate:
	$(PYTHON) scripts/candidate_check.py --codex "$(CODEX)"

install-smoke:
	$(PYTHON) scripts/install_smoke_test.py --codex "$(CODEX)"

markdown:
	npx --no-install markdownlint-cli2

commits:
	@test -n "$(BASE)" && test -n "$(HEAD)" || (echo "Usage: make commits BASE=<base-sha> HEAD=<head-sha>"; exit 2)
	$(PYTHON) scripts/check_conventional_commits.py "$(BASE)" "$(HEAD)"

release-plan:
	@test -n "$(BASE)" && test -n "$(HEAD)" || (echo "Usage: make release-plan BASE=<base-sha> HEAD=<head-sha>"; exit 2)
	$(PYTHON) scripts/prepare_release.py "$(BASE)" "$(HEAD)"

new-skill:
	$(PYTHON) scripts/new_skill.py

.PHONY: server-setup server-check catalogue infra-check infra-plan

server-setup:
	$(CARGO) fetch --locked

server-check: $(LLVM_COV)
	$(CARGO) fmt --all -- --check
	mkdir -p build
	$(CARGO) clippy --locked --all-targets --message-format=json -- -D warnings > build/clippy.json
	PATH="$(dir $(LLVM_COV)):$$PATH" $(CARGO) llvm-cov --locked --all-targets --lcov --output-path build/rust.lcov --fail-under-lines 90

catalogue:
	$(PYTHON) scripts/build_catalogue.py --output build/catalogue.json

infra-check: deployment-catalogue
	$(MAKE) server-package
	terraform -chdir=infra fmt -check -recursive
	TF_DATA_DIR="$(CURDIR)/build/terraform-check" terraform -chdir=infra init -backend=false -input=false
	TF_DATA_DIR="$(CURDIR)/build/terraform-check" terraform -chdir=infra validate

infra-plan:
	mkdir -p build
	terraform -chdir=infra plan -out=../build/infra.tfplan
	$(PYTHON) scripts/infracost_ci.py plan-summary

.PHONY: deployment-catalogue
deployment-catalogue:
	$(PYTHON) scripts/build_deployment.py

.PHONY: ci-deps infra-init infra-apply aws-deploy bootstrap-init bootstrap-plan bootstrap-apply workflow-lint

ci-deps:
	$(PYTHON) -m pip install --disable-pip-version-check -r requirements-ci.txt
	npm ci --ignore-scripts

infra-init:
	terraform -chdir=infra init -input=false -backend-config=backend.hcl

infra-apply:
	terraform -chdir=infra apply -input=false ../build/infra.tfplan

aws-deploy: catalogue
	$(MAKE) server-package
	$(MAKE) infra-init
	$(MAKE) infra-plan
	$(MAKE) infra-apply

bootstrap-init:
	terraform -chdir=infra/bootstrap init -input=false

bootstrap-plan:
	mkdir -p build
	terraform -chdir=infra/bootstrap plan -out=../../build/bootstrap.tfplan

bootstrap-apply:
	terraform -chdir=infra/bootstrap apply -input=false ../../build/bootstrap.tfplan

workflow-lint:
	actionlint

.PHONY: release-prepare release-publish aws-verify
release-prepare:
	bash scripts/prepare_marketplace_release.sh

release-publish:
	bash scripts/publish_marketplace_release.sh

aws-verify:
	$(PYTHON) scripts/verify_deployment.py

.PHONY: infra-migrate
infra-migrate:
	terraform -chdir=infra init -migrate-state -force-copy -input=false -backend-config=backend.hcl

.PHONY: pr-check rollback-reference
pr-check:
	bash scripts/check_pull_request.sh

rollback-reference:
	bash scripts/rollback_reference.sh

.PHONY: dependency-audit
dependency-audit: rust-audit
	$(PYTHON) -m pip_audit --disable-pip --require-hashes --cache-dir build/pip-audit-cache -r requirements-ci.txt
	npm audit --audit-level=high

.PHONY: dependency-lock coverage-report

dependency-lock:
	uv --system-certs pip compile requirements-ci.in --generate-hashes --universal --quiet --output-file requirements-ci.txt

coverage-report:
	mkdir -p build
	$(PYTHON) -m coverage xml -o build/coverage.xml
	@test -f build/rust.lcov

.PHONY: server-build server-package rust-audit

$(LLVM_COV):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/llvm-cov-0.9.4 cargo-llvm-cov --version 0.9.4

$(CARGO_AUDIT):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/audit-0.23.0 cargo-audit --version 0.23.0

$(CARGO_ZIGBUILD):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/zigbuild-0.24.1 cargo-zigbuild --version 0.24.1

server-build: $(CARGO_ZIGBUILD)
	PATH="$(dir $(CARGO_ZIGBUILD)):$(CURDIR)/$(VENV)/bin:$$PATH" $(CARGO) zigbuild --locked --release --target aarch64-unknown-linux-musl

server-package: server-build
	rm -rf build/server
	mkdir -p build/server
	cp $${CARGO_TARGET_DIR:-target}/aarch64-unknown-linux-musl/release/marketplace build/catalogue.json build/server/

rust-audit: $(CARGO_AUDIT)
	PATH="$(dir $(CARGO_AUDIT)):$$PATH" $(CARGO) audit --deny warnings

override SUBMISSION_APP_ID := $(value APP_ID)
override SUBMISSION_INSTALLATION_ID := $(value INSTALLATION_ID)
override SUBMISSION_KEY_FILE := $(value KEY_FILE)
export SUBMISSION_APP_ID SUBMISSION_INSTALLATION_ID SUBMISSION_KEY_FILE

.PHONY: submission-app-store
submission-app-store:
	$(PYTHON) scripts/configure_submissions.py

.PHONY: cost-pr cost-baseline
cost-pr:
	$(PYTHON) scripts/infracost_ci.py pr

cost-baseline:
	$(PYTHON) scripts/infracost_ci.py baseline
