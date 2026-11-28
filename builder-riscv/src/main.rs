use anyhow::Context;
use builder::ImageBuilder;
use ovmf_prebuilt::{Arch, FileType, Prebuilt, Source};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn main() -> anyhow::Result<()> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let kernel = Path::new(env!("CARGO_BIN_FILE_DOGLINKOS_2ND"));
    let image = workspace.join("DoglinkOS-2nd-riscv64.img");

    let files = BTreeMap::from([
        ("kernel", kernel.to_path_buf()),
        ("efi/boot/bootriscv64.efi", assets.join("BOOTRISCV64.EFI")),
        ("limine.conf", assets.join("limine.conf")),
    ]);
    ImageBuilder::build(files, &image).context("failed to create RV64 UEFI disk image")?;
    println!("Created RISC-V UEFI disk image at {}", image.display());

    if std::env::args().any(|arg| arg == "--boot") {
        boot(&image)?;
    }
    Ok(())
}

fn boot(image: &Path) -> anyhow::Result<()> {
    let firmware = Prebuilt::fetch(Source::LATEST, "target/ovmf-riscv64")
        .context("failed to fetch RISC-V UEFI firmware")?;
    let code = firmware.get_file(Arch::Riscv64, FileType::Code);
    let vars_source = firmware.get_file(Arch::Riscv64, FileType::Vars);
    let vars = image.with_extension("vars.fd");
    std::fs::copy(vars_source, &vars)
        .context("failed to create writable RISC-V UEFI variable store")?;

    let code_drive = format!(
        "if=pflash,format=raw,unit=0,readonly=on,file={}",
        code.display()
    );
    let vars_drive = format!("if=pflash,format=raw,unit=1,file={}", vars.display());
    let disk_drive = format!("if=none,format=raw,file={},id=disk0", image.display());
    let status = Command::new("qemu-system-riscv64")
        .args([
            "-machine",
            "virt",
            "-cpu",
            "rv64",
            "-m",
            "512m",
            "-smp",
            "1",
            "-net",
            "none",
            "-device",
            "ramfb",
            "-device",
            "qemu-xhci",
            "-device",
            "usb-kbd",
            "-device",
            "virtio-tablet-pci",
            "-device",
            "virtio-mouse-pci",
            "-serial",
            "mon:stdio",
            "-drive",
        ])
        .arg(code_drive)
        .args(["-drive"])
        .arg(vars_drive)
        .args(["-drive"])
        .arg(disk_drive)
        .args(["-device", "virtio-blk-device,drive=disk0"])
        .status()
        .context("failed to launch qemu-system-riscv64")?;

    if !status.success() {
        anyhow::bail!("qemu-system-riscv64 exited with {status}");
    }
    Ok(())
}
