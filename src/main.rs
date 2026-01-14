#![doc = include_str!("../README.md")]

use upower_dbus::{self, DeviceProxy, UPowerProxy}; 
use zbus::Connection;

use futures::stream::StreamExt;

use tokio::{ self, task::JoinHandle };

use std::collections::HashMap;


/// Check if a device is a bluez device or not
pub async fn is_bluez(dev: &DeviceProxy<'_>) -> bool {
    // Every bluetooth device's native path will start under /org/bluez
    dev.native_path().await.expect("Failed to get the native path for device").starts_with("/org/bluez")
}

/// Attempts to request the icon name from bluez
pub async fn get_bluez_icon(connection: &Connection, native_path: &str) -> Option<String> {
    // Send a method call without making a wrapper proxy for simplicity
    // Destination is the destination name
    // native_path is passed in as the path, as we want to call the API for our device
    // Interface are a bit like traits in rust
    // GetAll is the method to get all values in an interface 
    // It takes a string as an argument, being the interface we want to get data from
    let message = connection.call_method(
        Some("org.bluez"), 
        native_path, 
        Some("org.freedesktop.DBus.Properties"), 
        "GetAll",
        &("org.bluez.Device1")
    )
    .await
    .expect("Failed to get bluez properties");

    // Deserialize the DBus data to a rust Hashmap of String: Values
    let reply = message.body::<HashMap<String, zbus::zvariant::Value>>().unwrap();

    // Try to get the "Icon" field from the hashmap
    match &reply.get("Icon") {
        Some(value) => Some(value.to_string()),
        None => None
    }
}

/// Get the device's icon name from either UPower or Bluez
pub async fn get_icon(device: &DeviceProxy<'_>, connection: &Connection) -> String {
    // The icon name from upower
    // NOTE: bluetooth devices will almost always show up as "battery-missing-symbolic"
    // the actual icon name can be requested from bluez
    let icon_name = device.icon_name().await.unwrap();

    if icon_name == "battery-missing-symbolic" && is_bluez(&device).await {
        // Get the native path of the device
        // Note: this might not always be a filesystem path
        // for example bluetooth devices will always have a native path starting with
        // `/org/bluez` which is not an actual path, but a DBus path
        let native_path = device.native_path().await.unwrap();
        println!("path: {}", native_path);

        // Tries to get the path from Bluez
        match get_bluez_icon(&connection, &native_path).await {
            Some(bluez_icon) => bluez_icon,
            None => icon_name
        }
    } else {
        icon_name
    }
}

#[tokio::main]
async fn main() {
    // Take a seat at system level dbus
    // system level dbus is where things like bluez and upower live
    let connection = Connection::system().await.expect("Failed to connect to DBus");

    // Create a upower proxy
    // A proxy is the "man in the middle" that abstracts 
    // the low level details of sending DBus messages
    let upower = UPowerProxy::new(&connection).await.expect("Failed to create upower proxy");

    // Returns a list of device names that we can enumerate on
    // NOTE: This doesnt return a proxy, just the path we can make a proxy from
    let devices = upower.enumerate_devices().await.expect("Failed to get list of devices");


    let mut running: Vec<JoinHandle<()>> = Vec::new();
    
    // Enumerate the device paths
    for device in devices {
        // Create the device proxy
        let device = DeviceProxy::new(&connection, device).await.expect("Failed to connect to device proxy");

        // The name of the device
        let model = device.model().await.unwrap();
        println!("Device name: {}", model);

        // The reported battery pecrentage
        // Usually present on most devices
        // NOTE: This is not an exact value
        // Most devices will only report every 5-10%
        let percentage = device.percentage().await.unwrap();
        println!("Battery percentage: {}", percentage);

        // Get icon-name, fallback is "battery-missing-symbolic"
        let icon = get_icon(&device, &connection).await;
        println!("Icon: {}", icon);

        // Subscribe to a stream to get notified when a value changes
        // syntax is recieve_<VALUE NAME>.changed()
        let mut stream = device.receive_percentage_changed().await;

        // To await on streams dont forget to `have futures::stream::StreamExt`
        running.push(tokio::spawn(async move {
            while let Some(new) = stream.next().await {
                let new = match new.get().await {
                    Ok(new) => new, 
                    Err(e) => {
                        println!("Failed to get new value for recieve_percentage_changed stream: {e}");
                        continue;
                    }
                };

                println!("Device {} has changed its battery to {}", model, new);
            }
        }));
    }

    // Wait for all the running devices for battery updates
    for runner in running {
        runner.await.expect("Failed to await on thingy");
    }

}
