use anyhow::{Context, ensure};
use argh::FromArgs;
use builder::ImageBuilder;
use ovmf_prebuilt::{Arch, FileType, Prebuilt, Source};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const DTB_IMAGE_PATH: &str = "virt.dtb";
const LIMINE_CONFIG: &str = "limine.conf";
const LIMINE_NO_DTB_CONFIG: &str = "limine-no-dtb.conf";

#[derive(FromArgs)]
#[argh(description = "DoglinkOS-2nd RISC-V UEFI image builder")]
struct Args {
    #[argh(switch, short = 'b')]
    #[argh(description = "boot the constructed image")]
    boot: bool,

    #[argh(option)]
    #[argh(description = "device tree blob to package instead of dumping one from QEMU")]
    dtb: Option<PathBuf>,

    #[argh(switch)]
    #[argh(description = "disable QEMU ACPI and let Limine discover the firmware DTB")]
    acpi_off: bool,

    #[argh(switch)]
    #[argh(description = "use an AHCI storage controller instead of virtio-blk")]
    ahci: bool,

    #[argh(switch)]
    #[argh(description = "use an NVMe storage controller instead of virtio-blk")]
    nvme: bool,
}

fn main() -> anyhow::Result<()> {
    let args: Args = argh::from_env();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let kernel = Path::new(env!("CARGO_BIN_FILE_DOGLINKOS_2ND"));
    let image = workspace.join("DoglinkOS-2nd-riscv64.img");
    let generated_dtb = workspace.join("DoglinkOS-2nd-riscv64.dtb");
    ensure!(
        !args.acpi_off || args.dtb.is_none(),
        "--acpi-off cannot be combined with --dtb because the no-DTB Limine configuration does not load a DTB file"
    );
    ensure!(
        !(args.ahci && args.nvme),
        "--ahci and --nvme cannot be combined"
    );

    let limine_config = assets.join(if args.acpi_off {
        LIMINE_NO_DTB_CONFIG
    } else {
        LIMINE_CONFIG
    });
    println!(
        "Building RISC-V UEFI disk image for kernel at {:#?}",
        kernel
    );
    println!("Using Limine configuration at {:#?}", limine_config);

    let mut files = BTreeMap::from([
        ("kernel", kernel.to_path_buf()),
        ("efi/boot/bootriscv64.efi", assets.join("BOOTRISCV64.EFI")),
        ("limine.conf", limine_config),
    ]);
    if !args.acpi_off {
        let dtb = match args.dtb {
            Some(path) => {
                ensure!(
                    path.is_file(),
                    "DTB file does not exist: {}",
                    path.display()
                );
                path
            }
            None => dump_dtb(&generated_dtb)?,
        };
        println!("Using device tree blob at {:#?}", dtb);
        files.insert(DTB_IMAGE_PATH, dtb);
    }
    ImageBuilder::build(files, &image).context("failed to create RV64 UEFI disk image")?;
    println!("Created RISC-V UEFI disk image at {}", image.display());

    if args.boot {
        boot(&image, args.acpi_off, args.ahci, args.nvme)?;
    }
    Ok(())
}

fn dump_dtb(output: &Path) -> anyhow::Result<PathBuf> {
    let machine = format!("virt,dumpdtb={}", output.display());
    let status = Command::new("qemu-system-riscv64")
        .args([
            "-machine",
            machine.as_str(),
            "-cpu",
            "rv64,sstc=on,svpbmt=on",
            "-m",
            "512m",
            "-smp",
            "1",
            "-net",
            "none",
            "-global",
            "virtio-mmio.force-legacy=false",
            "-device",
            "ramfb",
            "-device",
            "virtio-keyboard-device",
            "-display",
            "none",
            "-S",
        ])
        .status()
        .context("failed to run QEMU to dump the RISC-V device tree")?;
    ensure!(
        status.success(),
        "QEMU failed while dumping the RISC-V device tree: {status}"
    );
    ensure!(
        output.is_file(),
        "QEMU did not create device tree blob: {}",
        output.display()
    );
    println!("Generated RISC-V device tree at {}", output.display());
    Ok(output.to_path_buf())
}

fn boot(image: &Path, acpi_off: bool, ahci: bool, nvme: bool) -> anyhow::Result<()> {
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
    let machine = if acpi_off { "virt,acpi=off" } else { "virt" };
    let mut qemu = Command::new("qemu-system-riscv64");
    qemu.args([
        "-machine",
        machine,
        "-cpu",
        "rv64,sstc=on,svpbmt=on",
        "-m",
        "512m",
        "-smp",
        "1",
        "-net",
        "none",
        "-global",
        "virtio-mmio.force-legacy=false",
        "-device",
        "ramfb",
        "-device",
        "virtio-keyboard-device",
        "-serial",
        "mon:stdio",
        "-drive",
    ])
    .arg(code_drive)
    .args(["-drive"])
    .arg(vars_drive)
    .args(["-drive"])
    .arg(disk_drive);
    if ahci {
        qemu.args([
            "-device",
            "ahci,id=ahci",
            "-device",
            "ide-hd,drive=disk0,bus=ahci.0",
        ]);
    } else if nvme {
        qemu.args(["-device", "nvme,drive=disk0,serial=deadbeef"]);
    } else {
        qemu.args(["-device", "virtio-blk-device,drive=disk0"]);
    }
    let status = qemu
        .status()
        .context("failed to launch qemu-system-riscv64")?;

    if !status.success() {
        anyhow::bail!("qemu-system-riscv64 exited with {status}");
    }
    Ok(())
}
