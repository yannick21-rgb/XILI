#!/usr/bin/env bash
# =============================================================================
# XILI — Automatique de construction et de test
# Construit l'OS depuis le kernel jusqu'à la validation de tous les jalons.
# Usage : ./automatiser_construction.sh [--mode all|quick|ci]
# =============================================================================

set -euo pipefail

# Hermès/cron ne proposent pas ~/.cargo/bin dans PATH : cargo, rustc et make
# sont hors chemin. Ajout explicite avant toute invocation.
export PATH="$HOME/.cargo/bin:$PATH"

PROJECT_DIR="${XILI_DIR:-$HOME/XILI}"
LOG_DIR="${XILI_DIR:-$HOME/XILI}/logs"
BUILD_LOG="${LOG_DIR}/build.log"
TEST_LOG="${LOG_DIR}/test.log"
UEFI_LOG="${LOG_DIR}/uefi.log"
LAST_STATUS="${LOG_DIR}/last_status.txt"
LOCK_FILE="${LOG_DIR}/automate.lock"

# Gestion du verrou (arbitrage pour un seul job en cours)
acquire_lock() {
    mkdir -p "$LOG_DIR" 2>/dev/null || true
    if [ -e "$LOCK_FILE" ] || [ -d "$LOCK_FILE" ]; then
        local pid
        pid=$(cat "$LOCK_FILE" 2>/dev/null)
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            echo "🔒 Autre tâche en cours (PID $pid). Attente..." >&2
            exit 0
        else
            rm -rf "$LOCK_FILE" 2>/dev/null
        fi
    fi
    touch "$LOCK_FILE"
    echo $$ > "$LOCK_FILE"
}

release_lock() {
    rmdir "$LOCK_FILE" 2>/dev/null || true
}

# Capture d'état sous la forme JSON pour suivi continue
capture_state() {
    local timestamp
    timestamp=$(date -u +"%Y-%m-%dT%H:%M:%SZ")
    cat > "$LAST_STATUS" <<EOF
{
  "timestamp": "$timestamp",
  "project": "XILI",
  "branch": "$(git -C "$PROJECT_DIR" rev-parse --abbrev-ref HEAD 2>/dev/null || echo 'unknown')",
  "commit": "$(git -C "$PROJECT_DIR" rev-parse HEAD 2>/dev/null || echo 'unknown')",
  "status": "$1",
  "log": "$2"
}
EOF
}

# =============================================================================
# Étape 1 : Build
# =============================================================================
build_kernel() {
    echo "=== Étape 1 : Build du noyau ==="
    mkdir -p "$LOG_DIR"
    cd "$PROJECT_DIR"
    RUSTFLAGS="-C no-redzone=yes -C relocation-model=static -C code-model=kernel -C link-arg=-nostdlib -C link-arg=-nodefaultlibs -C link-arg=-Wl,--exclude-libs=Scrt1.o -C link-arg=-Wl,--gc-sections -C link-arg=-no-pie -C link-arg=-Wl,--build-id=none -C link-arg=-T$(pwd)/kernel/linker.ld" \
        cargo build --release 2>&1 | tee "$BUILD_LOG"
    echo "✅ Build terminé : $(ls -lh target/x86_64-unknown-linux-gnu/release/kernel 2>/dev/null | awk '{print $5}')"
}

# =============================================================================
# Étape 2 : Build des artefacts
# =============================================================================
build_artifacts() {
    echo "=== Étape 2 : Construction des artefacts ==="
    cd "$PROJECT_DIR"

    echo "--- ISO (BIOS) ---"
    make iso 2>&1 | tail -3

    echo "--- ISO UEFI ---"
    make iso-uefi 2>&1 | tail -3

    echo "--- ESP (UEFI disk) ---"
    make esp 2>&1 | tail -3

    echo "✅ Artéfacts construits : $(ls -lh xili.iso xili-uefi.iso xili-esp.img 2>/dev/null | awk '{print $5}' | tr '\n' ' ')"
}

# =============================================================================
# Étape 3 : Tests
# =============================================================================
run_tests() {
    echo "=== Étape 3 : Tests d'acceptation ==="
    cd "$PROJECT_DIR"

    local test_pass=0
    local test_fail=0
    local test_name=""
    local test_result=""

    # Test 1 : Test BIOS de base
    test_name="J1+J2+J2.5c+J2.6+J2.7+J2.8+J3.4+J4.2+J7.2-J7.3 (BIOS)"
    echo "--- Test : $test_name"
    if make test 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 2 : Test stockage J6
    test_name="J6 IDE + ext2"
    echo "--- Test : $test_name"
    if make test-storage 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 3 : Test réseau J5
    test_name="J5 virtio-net"
    echo "--- Test : $test_name"
    if make test-net 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 4 : Test UEFI
    test_name="UEFI ISO + ESP"
    echo "--- Test : $test_name"
    if make test-uefi 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 5 : ISO hybride booté en UEFI (chemin matériel réel : portable
    # sans port COM, pilotes image efi_gop requis pour le framebuffer).
    test_name="ISO hybride en UEFI (matériel réel)"
    echo "--- Test : $test_name"
    if make test-uefi-hybrid 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 6 : Test busybox
    test_name="J4.2 BusyBox sh"
    echo "--- Test : $test_name"
    if make test-busybox 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi
    sleep 1

    # Test 7 : Barre haute du bureau (DESIGN.md §10.1) — bande + filet +
    # emblème + horloge RTC + thème, et absence du panneau/dock refusés.
    test_name="Barre haute §10.1 (bureau)"
    echo "--- Test : $test_name"
    if make test-barre 2>&1 | tail -5; then
        echo "✅ $test_name"
        ((test_pass++))
    else
        echo "❌ $test_name"
        ((test_fail++))
    fi

    echo "=== Résumé des tests ==="
    echo "✅ Passés : $test_pass"
    echo "❌ Échoués : $test_fail"

    if [ "$test_fail" -eq 0 ]; then
        echo "🎉 TOUS LES TESTS PASSENT"
        return 0
    else
        return 1
    fi
}

# =============================================================================
# Étape 4 : Rapport
# =============================================================================
generate_report() {
    local status="$1"
    local report_file="$2"

    cat > "$report_file" <<EOF
# Rapport d'avancement XILI — $(date '+%Y-%m-%d %H:%M:%S')

## Résumé
- **Statut** : $status
- **Branche** : $(git -C "$PROJECT_DIR" rev-parse --abbrev-ref HEAD 2>/dev/null)
- **Commit** : $(git -C "$PROJECT_DIR" rev-parse HEAD 2>/dev/null)
- **Tests passés** : $(grep -c "✅" "$TEST_LOG" 2>/dev/null || echo "0")
- **Tests échoués** : $(grep -c "❌" "$TEST_LOG" 2>/dev/null || echo "0")

## Jalons

$(awk '/^## Jalon/{print "### " $0; next} /^\*\*[0-9]+\*\*/{print "  - "$0}' "$PROJECT_DIR/docs/ROADMAP.md" | head -20)

## Derniers logs
### Build
$(tail -10 "$BUILD_LOG" 2>/dev/null)

### Test BIOS
$(tail -20 "$TEST_LOG" 2>/dev/null)

EOF

    echo "📄 Rapport généré : $report_file"
}

# =============================================================================
# Étape 5 : Nettoyage
# =============================================================================
cleanup() {
    release_lock
    echo "=== Fin de l'exécution automatique ==="
}

# =============================================================================
# Main
# =============================================================================
main() {
    local mode="${1:-all}"
    local start_time=$(date +%s)
    local exit_code=0

    echo "🚀 Démarrage de l'automatisation XILI (mode: $mode)"
    echo "📁 Répertoire: $PROJECT_DIR"
    echo "🕐 $(date '+%Y-%m-%d %H:%M:%S')"

    acquire_lock
    trap cleanup EXIT

    # Assure que les répertoires existent
    mkdir -p "$LOG_DIR"

    # Étape 1 : Build
    build_kernel || { echo "❌ Build échoué"; capture_state "FAIL" "build"; exit 1; }

    # Étape 2 : Artéfacts
    build_artifacts || { echo "❌ Construction des artéfacts échouée"; }

    # Étape 3 : Tests
    if run_tests; then
        echo "🎉 Tous les tests passent"
    else
        echo "⚠️  Quelques tests ont échoué"
        exit_code=1
    fi

    # État final
    if [ $exit_code -eq 0 ]; then
        capture_state "SUCCESS" "All tests passed"
        echo "✅ XILI constructeur automatique terminé avec succès"
    else
        capture_state "FAIL" "Some tests failed"
        echo "❌ XILI constructeur automatique terminé avec des échecs"
    fi

    exit $exit_code
}

main "$@"
