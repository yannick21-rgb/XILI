fn main() {
    // Empêcher le linker (cc) d'inclure les fichiers de démarrage
    // (Scrt1.o / crti.o / crtn.o) qui définissent `_start`, ce qui
    // entre en conflit avec le `_start` fourni par boot.s (section
    // .boottext). Ces fichiers sont inutiles pour un noyau freestanding.
    println!("cargo:rustc-link-arg=-nostartfiles");
    // Permet aux smoke tests d'utiliser une archive initrd temporaire sans
    // remplacer l'image suivie dans assets/.
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let initrd = std::env::var("XILI_INITRD")
        .unwrap_or_else(|_| format!("{}/../assets/initrd.cpio", manifest_dir));
    let initrd = std::fs::canonicalize(&initrd).expect("XILI_INITRD introuvable");
    println!("cargo:rustc-env=XILI_INITRD={}", initrd.display());
    println!("cargo:rerun-if-changed={}", initrd.display());
    println!("cargo:rerun-if-env-changed=XILI_INITRD");
    println!("cargo:rerun-if-env-changed=XILI_BUSYBOX_CMD");
    // XILI_USERLAND change le userland compilé dans le noyau (option_env!
    // dans main.rs). Sans ce suivi, cargo garde un noyau « desktop » après
    // `make iso-desktop` et le `make iso` suivant embarque le mauvais
    // userland jusqu'au prochain changement de source.
    println!("cargo:rerun-if-env-changed=XILI_USERLAND");

    // Linker script (layout higher-half, BSS, symboles _bss_start/_bss_end/_kend)
    let kernel_linker = format!("{}/linker.ld", manifest_dir);
    println!("cargo:rustc-link-arg=-T{}", kernel_linker);
    println!("cargo:rerun-if-changed={}", kernel_linker);
}
