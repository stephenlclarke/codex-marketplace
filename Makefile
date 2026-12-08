.DEFAULT_GOAL := all

COVERAGE_MINIMUM ?= 90
CARGO ?= cargo
LLVM_COV := $(CURDIR)/build/tools/llvm-cov-0.9.4/bin/cargo-llvm-cov
CARGO_ZIGBUILD := $(CURDIR)/build/tools/zigbuild-0.24.1/bin/cargo-zigbuild
CARGO_AUDIT := $(CURDIR)/build/tools/audit-0.23.0/bin/cargo-audit
RIPSECRETS := $(CURDIR)/build/tools/ripsecrets-0.1.11/bin/ripsecrets
MAINTAINER := $(if $(CARGO_TARGET_DIR),$(CARGO_TARGET_DIR),$(CURDIR)/target)/debug/marketplace-maintainer
export PATH := $(CURDIR)/build/tools/ruff-0.17.6:$(PATH)
export CARGO_ZIGBUILD_CACHE_DIR := $(CURDIR)/build/cache/zigbuild
export ZIG_GLOBAL_CACHE_DIR := $(CURDIR)/build/cache/zig
CODEX ?= $(if $(wildcard node_modules/.bin/codex),$(CURDIR)/node_modules/.bin/codex,codex)

override NEW_SKILL_NAME := $(value NAME)
override NEW_SKILL_DESCRIPTION := $(value DESCRIPTION)
override NEW_SKILL_DISPLAY_NAME := $(value DISPLAY_NAME)
override NEW_SKILL_SHORT_DESCRIPTION := $(value SHORT_DESCRIPTION)
override NEW_SKILL_CATEGORY := $(value CATEGORY)
override NEW_SKILL_CAPABILITY := $(value CAPABILITY)
override NEW_SKILL_DEFAULT_PROMPT := $(value DEFAULT_PROMPT)
export NEW_SKILL_NAME NEW_SKILL_DESCRIPTION NEW_SKILL_DISPLAY_NAME
export NEW_SKILL_SHORT_DESCRIPTION NEW_SKILL_CATEGORY NEW_SKILL_CAPABILITY NEW_SKILL_DEFAULT_PROMPT

override SUBMISSION_APP_ID := $(value APP_ID)
override SUBMISSION_INSTALLATION_ID := $(value INSTALLATION_ID)
override SUBMISSION_KEY_FILE := $(value KEY_FILE)
export SUBMISSION_APP_ID SUBMISSION_INSTALLATION_ID SUBMISSION_KEY_FILE

.PHONY: all setup ci-deps maintainer check release-check validate validate-pending native-contract native-contract-pending test security candidate install-smoke markdown commits release-plan new-skill
all: check
setup ci-deps:
	npm ci --ignore-scripts
	$(CARGO) fetch --locked
	$(MAKE) maintainer
	"$(MAINTAINER)" install-ruff
maintainer:
	$(CARGO) build --locked -p marketplace-maintainer
check: server-check validate-pending native-contract-pending security candidate markdown
release-check: server-check validate native-contract security install-smoke markdown
validate native-contract: maintainer
	"$(MAINTAINER)" validate
validate-pending native-contract-pending: maintainer
	"$(MAINTAINER)" validate --allow-pending-publish
test:
	$(CARGO) test --locked --workspace --all-targets
security: dependency-audit $(RIPSECRETS) maintainer
	"$(MAINTAINER)" secret-check
candidate: maintainer
	"$(MAINTAINER)" candidate --codex "$(CODEX)"
install-smoke: maintainer
	"$(MAINTAINER)" install-smoke --codex "$(CODEX)"
markdown:
	npx --no-install markdownlint-cli2
commits: maintainer
	"$(MAINTAINER)" commits "$(BASE)" "$(HEAD)"
release-plan: maintainer
	"$(MAINTAINER)" release-plan "$(BASE)" "$(HEAD)"
new-skill: maintainer
	"$(MAINTAINER)" new-skill

.PHONY: server-setup server-check catalogue deployment-catalogue infra-check infra-plan infra-init infra-apply aws-deploy aws-verify
server-setup:
	$(CARGO) fetch --locked
server-check: $(LLVM_COV)
	$(CARGO) fmt --all -- --check
	mkdir -p build
	$(CARGO) clippy --locked --workspace --all-targets --message-format=json -- -D warnings > build/clippy.json
	PATH="$(dir $(LLVM_COV)):$$PATH" $(CARGO) llvm-cov --locked --workspace --all-targets --lcov --output-path build/rust.lcov --fail-under-lines $(COVERAGE_MINIMUM)
catalogue: maintainer
	"$(MAINTAINER)" catalogue --output build/catalogue.json
deployment-catalogue: maintainer
	"$(MAINTAINER)" deployment-catalogue
infra-check: deployment-catalogue
	$(MAKE) server-package
	terraform -chdir=infra fmt -check -recursive
	TF_DATA_DIR="$(CURDIR)/build/terraform-check" terraform -chdir=infra init -backend=false -input=false
	TF_DATA_DIR="$(CURDIR)/build/terraform-check" terraform -chdir=infra validate
infra-init:
	terraform -chdir=infra init -input=false -backend-config=backend.hcl
infra-plan: maintainer
	mkdir -p build
	terraform -chdir=infra plan -out=../build/infra.tfplan
	"$(MAINTAINER)" plan-summary
infra-apply:
	terraform -chdir=infra apply -input=false ../build/infra.tfplan
.PHONY: infra-recover-user-pool
infra-recover-user-pool:
	terraform -chdir=infra untaint aws_cognito_user_pool.users
aws-deploy: catalogue
	$(MAKE) server-package infra-init
	"$(MAINTAINER)" deploy
aws-verify: maintainer
	"$(MAINTAINER)" aws-verify

.PHONY: bootstrap-init bootstrap-plan bootstrap-apply workflow-lint release-prepare release-publish pr-check rollback-reference
bootstrap-init:
	terraform -chdir=infra/bootstrap init -input=false
bootstrap-plan:
	mkdir -p build
	terraform -chdir=infra/bootstrap plan -out=../../build/bootstrap.tfplan
bootstrap-apply:
	terraform -chdir=infra/bootstrap apply -input=false ../../build/bootstrap.tfplan
workflow-lint:
	actionlint
release-prepare: maintainer
	"$(MAINTAINER)" release-prepare
release-publish: maintainer
	"$(MAINTAINER)" release-publish
pr-check: maintainer
	"$(MAINTAINER)" pr-check
rollback-reference: maintainer
	"$(MAINTAINER)" rollback-reference

.PHONY: dependency-audit dependency-lock coverage-report rust-audit server-build server-package submission-app-store cost-pr cost-baseline rollback-cleanup
dependency-audit: rust-audit
	npm audit --audit-level=high
dependency-lock:
	$(CARGO) generate-lockfile
coverage-report:
	@test -f build/rust.lcov
$(LLVM_COV):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/llvm-cov-0.9.4 cargo-llvm-cov --version 0.9.4
$(CARGO_AUDIT):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/audit-0.23.0 cargo-audit --version 0.23.0
$(CARGO_ZIGBUILD):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/zigbuild-0.24.1 cargo-zigbuild --version 0.24.1
$(RIPSECRETS):
	$(CARGO) install --locked --root $(CURDIR)/build/tools/ripsecrets-0.1.11 ripsecrets --version 0.1.11
server-build: $(CARGO_ZIGBUILD) maintainer
	"$(MAINTAINER)" install-zig
	PATH="$(dir $(CARGO_ZIGBUILD)):$(CURDIR)/build/tools/zig-0.17.1:$$PATH" $(CARGO) zigbuild --locked --release --target aarch64-unknown-linux-musl -p marketplace --bin marketplace
server-package: server-build
	rm -rf build/server
	mkdir -p build/server
	cp $${CARGO_TARGET_DIR:-target}/aarch64-unknown-linux-musl/release/marketplace build/server/bootstrap
	cp build/catalogue.json build/server/
rust-audit: $(CARGO_AUDIT)
	PATH="$(dir $(CARGO_AUDIT)):$$PATH" $(CARGO) audit --deny warnings
submission-app-store: maintainer
	"$(MAINTAINER)" submission-app-store
cost-pr: maintainer
	"$(MAINTAINER)" cost-pr
cost-baseline: maintainer
	"$(MAINTAINER)" cost-baseline
rollback-cleanup: maintainer
	"$(MAINTAINER)" rollback-artifacts --previous-key "$(PREVIOUS_KEY)" $(if $(filter true,$(APPLY)),--apply,)
