use anyhow::{Context, ensure};
use argh::FromArgs;
use builder::{FatBuilder, ImageBuilder, build_usb_storage_image};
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

    #[argh(switch)]
    #[argh(
        description = "boot without a display and use stdin/stdout for the guest serial console"
    )]
    headless: bool,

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

    #[argh(switch)]
    #[argh(description = "attach the generated USB BOT test disk at startup")]
    usb_storage: bool,

    #[argh(switch)]
    #[argh(description = "add an empty qemu-xhci controller for USB hotplug tests")]
    xhci: bool,

    #[argh(switch)]
    #[argh(description = "disable qemu-xhci USB 3 root ports (p3=0)")]
    xhci_usb2_only: bool,

    #[argh(option)]
    #[argh(description = "path for the generated USB BOT test disk")]
    usb_storage_image: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let args: Args = argh::from_env();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let kernel = Path::new(env!("CARGO_BIN_FILE_DOGLINKOS_2ND"));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let initrd = workspace.join("initrd-riscv64.img");
    FatBuilder::create(
        BTreeMap::from([
            (
                "/sbin/doglinked",
                PathBuf::from(env!("CARGO_BIN_FILE_DOGLINKED")),
            ),
            (
                "/bin/exiter",
                PathBuf::from(env!("CARGO_BIN_FILE_INFINITE_LOOP")),
            ),
            (
                "/bin/ipc-demo",
                PathBuf::from(env!("CARGO_BIN_FILE_IPC_DEMO")),
            ),
            (
                "/bin/imgview",
                PathBuf::from(env!("CARGO_BIN_FILE_IMGVIEW")),
            ),
            ("/bin/upppd", PathBuf::from(env!("CARGO_BIN_FILE_UPPPD"))),
            ("/res/test2.png", workspace.join("builder/assets/test2.png")),
        ]),
        &initrd,
    )
    .context("failed to build RISC-V initrd")?;
    println!("Created RISC-V initrd at {}", initrd.display());
    let image = workspace.join("DoglinkOS-2nd-riscv64.img");
    let generated_dtb = workspace.join("DoglinkOS-2nd-riscv64.dtb");
    let usb_storage_path = args
        .usb_storage_image
        .clone()
        .unwrap_or_else(|| workspace.join("usb-hotplug-test-riscv64.img"));
    if args.usb_storage || args.usb_storage_image.is_some() {
        build_usb_storage_image(&usb_storage_path)
            .context("failed to build USB storage test image")?;
        println!(
            "Created USB BOT test image at {}",
            usb_storage_path.display()
        );
    }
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
        ("initrd.img", initrd),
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
        boot(
            &image,
            args.headless,
            args.acpi_off,
            args.ahci,
            args.nvme,
            args.usb_storage,
            args.xhci,
            args.xhci_usb2_only,
            &usb_storage_path,
        )?;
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

fn boot(
    image: &Path,
    headless: bool,
    acpi_off: bool,
    ahci: bool,
    nvme: bool,
    usb_storage: bool,
    xhci: bool,
    xhci_usb2_only: bool,
    usb_storage_path: &Path,
) -> anyhow::Result<()> {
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
        if headless { "stdio" } else { "mon:stdio" },
        "-drive",
    ])
    .arg(code_drive)
    .args(["-drive"])
    .arg(vars_drive)
    .args(["-drive"])
    .arg(disk_drive);
    if headless {
        qemu.args(["-display", "none", "-monitor", "none"]);
    }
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

    let needs_xhci = xhci || xhci_usb2_only || usb_storage;
    if needs_xhci {
        let xhci_device = if xhci_usb2_only || usb_storage {
            "qemu-xhci,id=xhci,p3=0"
        } else {
            "qemu-xhci,id=xhci"
        };
        qemu.args(["-device", xhci_device]);
    }
    if usb_storage {
        let usb_drive = format!(
            "if=none,format=raw,readonly=on,id=usb-storage-drive,file={}",
            usb_storage_path.display()
        );
        qemu.args([
            "-drive",
            usb_drive.as_str(),
            "-device",
            "usb-storage,id=usb-storage-start,drive=usb-storage-drive,bus=xhci.0",
        ]);
    }

    let status = qemu
        .status()
        .context("failed to launch qemu-system-riscv64")?;

    if !status.success() {
        anyhow::bail!("qemu-system-riscv64 exited with {status}");
    }
    Ok(())
}
