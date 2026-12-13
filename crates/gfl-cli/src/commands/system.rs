use gfl_platform::{native_disk_service, native_host_service};

use crate::commands::CliError;

pub fn cmd_host_info(read_wifi: bool, preflight: bool) -> Result<(), CliError> {
    let host = native_host_service();
    if preflight {
        let report = host.run_preflight_scan();
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        let defaults = host.detect_host_defaults();
        println!("{}", serde_json::to_string_pretty(&defaults)?);
    }
    if read_wifi {
        match host.read_current_wifi()? {
            Some(w) => println!(
                "Active Wi-Fi: ssid={:?}, security={:?}, hidden={}",
                w.ssid,
                w.effective_security(),
                w.hidden
            ),
            None => println!("Active Wi-Fi: none detected"),
        }
    }
    Ok(())
}

pub fn cmd_disks(include_fixed_usb: bool) -> Result<(), CliError> {
    let disks = native_disk_service().list_usb_disks(include_fixed_usb)?;
    println!("{}", serde_json::to_string_pretty(&disks)?);
    Ok(())
}

pub fn cmd_benchmark_disk(
    disk: String,
    allow_fixed_usb: bool,
    expected_size: Option<u64>,
    expected_serial: Option<String>,
    json: bool,
) -> Result<(), CliError> {
    let report = native_disk_service().benchmark_usb_for_togo(
        &disk,
        allow_fixed_usb,
        expected_size,
        expected_serial.as_deref(),
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!(
        "Linux To Go 4K Random-Write Benchmark ({}, {:.1} GB, method={:?}):",
        report.disk_id,
        report.size_bytes as f64 / 1_000_000_000.0,
        report.method
    );
    println!(
        "  4K Random Write : {:.2} MB/s ({:.0} IOPS, {} samples in {} ms)",
        report.random_4k_write_mbps, report.iops_4k, report.samples_written, report.elapsed_ms
    );
    println!(
        "  Capacity Gate   : {}",
        if report.passes_capacity_gate {
            "PASS (>= 32 GB)"
        } else {
            "FAIL (< 32 GB)"
        }
    );
    println!(
        "  4K Speed Gate   : {}",
        if report.passes_speed_gate {
            "PASS (>= 5.0 MB/s)"
        } else {
            "FAIL (< 5.0 MB/s)"
        }
    );
    if !report.qualified_for_linux_to_go {
        return Err(CliError::Msg(report.rejection_reason.unwrap_or_else(
            || "USB drive failed Linux To Go hardware qualification".into(),
        )));
    }
    println!("  Verdict         : QUALIFIED for Linux To Go Portable SSD");
    Ok(())
}
