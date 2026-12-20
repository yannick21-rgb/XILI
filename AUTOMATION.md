# XILI — Automatique de construction

> Pipeline automatisé de construction et de test de l'OS XILI.
> Construit jusqu'à la validation de tous les jalons jusqu'à ce que l'OS soit
> complètement terminé.

## 🎯 Objectif

Automatiser la construction et le test du noyau XILI jusqu'à ce que l'OS soit
entièrement terminé (tous les jalons J0-J10 validés).

## 📁 Fichiers

| Fichier | Rôle |
|---|---|
| `automatiser_construction.sh` | Script principal d'automatisation |
| `logs/build.log` | Journal de construction |
| `logs/test.log` | Journal des tests |
| `logs/uefi.log` | Journal des tests UEFI |
| `logs/last_status.txt` | Dernier statut en JSON |

## 🚀 Usage

```bash
cd ~/XILI

# Mode complet (tous les tests)
./automatiser_construction.sh all

# Mode rapide (build + test BIOS uniquement)
./automatiser_construction.sh quick

# Mode CI (build + tous les tests)
./automatiser_construction.sh ci
```

## 🧱 Architecture du pipeline

```
┌─────────────────────────────────────────────────────────────┐
│  1. Build du noyau          → cargo build --release         │
│  2. Construction des artéfacts│  make iso + iso-uefi + esp  │
│  3. Exécution des tests     → make test, test-storage,      │
│                              test-net, test-uefi,            │
│                              test-uefi-hybrid, test-barre,   │
│                              test-busybox                    │
│  4. Rapport                 → logs/latest_report.md         │
└─────────────────────────────────────────────────────────────┘
```

## 📋 Jalons à valider

| Jalon | Livrables | Test d'acceptation |
|---|---|---|
| J0 | Outillage, CI, docs | `make test` → OK |
| J1 | Boot + console | `J1: noyau charge` |
| J2 | Mémoire | `J2.3: tables de pages + higher-half OK` |
| J3 | Processus, syscalls, shell | `busybox sh` fonctionnel |
| J4 | Alpine, userland | `apk update` + `bash` + `python3` |
| J5 | Réseau | `ping 1.1.1.1`, `curl https://example.com` |
| J6 | Stockage robuste | `fsync`/`sync` corrects, données préservées |
| J7 | Graphique + compositeur | `weston-info` + clients Wayland fonctionnels |
| J8 | Wine / Windows | `notepad.exe` s'ouvre |
| J9 | 32 bits / WoW64 | Binaire ELF32 roule |
| J10 | Matériel réel + daily driver | 30 jours d'usage sans fallback |

## 🔄 Mise en œuvre continue

Un cron est configuré pour exécuter ce script quotidiennement :
```bash
crontab -e
# Ajoute : 0 6 * * * /home/jhpy/XILI/automatiser_construction.sh all
```

## ⚙️ Variables d'environnement

| Variable | Valeur par défaut | Rôle |
|---|---|---|
| `XILI_DIR` | `$HOME/XILI` | Répertoire racine du projet |
| `LOG_DIR` | `$XILI_DIR/logs` | Répertoire des logs |
| `LOCK_FILE` | `$LOG_DIR/automate.lock` | Verrou d'arbitrage |

## ✅ Critère de « terminé »

Selon `docs/ROADMAP.md` :
1. Le code compile sans warning
2. `make test` passe
3. Le test d'acceptation du jalon passe
4. Aucune régression sur les jalons précédents
5. Note de 5 lignes dans `docs/JOURNAL.md`
