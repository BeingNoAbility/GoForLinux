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
