#[cfg(target_os = "windows")]
use eeaao_core::{
    char_to_hid, KeyboardReport, MouseReport, BATTERY_LEVEL_UUID, BATTERY_SERVICE_UUID,
    DEVICE_INFO_SERVICE_UUID, HID_CONTROL_POINT_UUID, HID_INFORMATION_UUID, HID_INFORMATION_VALUE,
    HID_SERVICE_UUID, MANUFACTURER_NAME_UUID, MODEL_NUMBER_UUID, PNP_ID_UUID, PROTOCOL_MODE_UUID,
    REPORT_MAP_UUID, REPORT_MAP_VALUE, REPORT_REFERENCE_UUID, REPORT_UUID,
};
use eeaao_core::HidFrame;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
#[cfg(target_os = "windows")]
use windows::core::{GUID, HSTRING};
#[cfg(target_os = "windows")]
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementDataSection, BluetoothLEAdvertisementPublisher,
};
#[cfg(target_os = "windows")]
use windows::Devices::Bluetooth::BluetoothAdapter;
#[cfg(target_os = "windows")]
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicProperties, GattLocalCharacteristic, GattLocalCharacteristicParameters,
    GattLocalDescriptorParameters, GattProtectionLevel, GattServiceProvider,
    GattServiceProviderAdvertisementStatus, GattServiceProviderAdvertisingParameters,
};
#[cfg(target_os = "windows")]
use windows::Devices::Radios::RadioState;
#[cfg(target_os = "windows")]
use windows::Foundation::TypedEventHandler;
#[cfg(target_os = "windows")]
use windows::Storage::Streams::{Buffer, DataWriter, IBuffer};

#[derive(Debug, Clone)]
pub struct BleSnapshot {
    pub adapter_ok: bool,
    pub radio_on: bool,
    pub advertising: bool,
    pub paired_clients: usize,
    pub client_names: Vec<String>,
    pub status_text: String,
    pub last_error: Option<String>,
    pub custom_adv_active: bool,
}

impl Default for BleSnapshot {
    fn default() -> Self {
        Self {
            adapter_ok: false,
            radio_on: false,
            advertising: false,
            paired_clients: 0,
            client_names: Vec::new(),
            status_text: "Starting Bluetooth HID...".into(),
            last_error: None,
            custom_adv_active: false,
        }
    }
}

pub struct BleHidHandle {
    tx: mpsc::UnboundedSender<HidFrame>,
    snapshot: Arc<Mutex<BleSnapshot>>,
    stop: Arc<AtomicBool>,
}

impl BleHidHandle {
    pub fn send(&self, frame: HidFrame) {
        let _ = self.tx.send(frame);
    }

    pub fn release_all(&self) {
        let _ = self.tx.send(HidFrame::Keyboard([0u8; 8]));
        let _ = self.tx.send(HidFrame::Mouse([0u8; 7]));
        let _ = self.tx.send(HidFrame::Consumer([0u8]));
    }

    pub fn snapshot(&self) -> BleSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn is_ready(&self) -> bool {
        let s = self.snapshot.lock().unwrap();
        s.adapter_ok && s.radio_on && s.paired_clients > 0
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(target_os = "windows")]
mod win_ble {
    use super::*;

fn uuid16(id: u16) -> GUID {
    GUID::from_values(
        id as u32,
        0x0000,
        0x1000,
        [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
    )
}

fn bytes_to_ibuffer(bytes: &[u8]) -> windows::core::Result<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    writer.DetachBuffer()
}

fn read_char_params(value: &[u8], encrypted: bool) -> windows::core::Result<GattLocalCharacteristicParameters> {
    let p = GattLocalCharacteristicParameters::new()?;
    p.SetCharacteristicProperties(GattCharacteristicProperties::Read)?;
    p.SetReadProtectionLevel(if encrypted {
        GattProtectionLevel::EncryptionRequired
    } else {
        GattProtectionLevel::Plain
    })?;
    p.SetStaticValue(&bytes_to_ibuffer(value)?)?;
    Ok(p)
}

fn input_report_params() -> windows::core::Result<GattLocalCharacteristicParameters> {
    let p = GattLocalCharacteristicParameters::new()?;
    p.SetCharacteristicProperties(
        GattCharacteristicProperties::Read | GattCharacteristicProperties::Notify,
    )?;
    p.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    Ok(p)
}

fn report_ref_params(report_id: u8, report_type: u8) -> windows::core::Result<GattLocalDescriptorParameters> {
    let d = GattLocalDescriptorParameters::new()?;
    d.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    d.SetStaticValue(&bytes_to_ibuffer(&[report_id, report_type])?)?;
    Ok(d)
}

struct GattHolders {
    _hid_provider: GattServiceProvider,
    _batt_provider: Option<GattServiceProvider>,
    _dis_provider: Option<GattServiceProvider>,
    _name_publisher: Option<BluetoothLEAdvertisementPublisher>,
    kb_char: GattLocalCharacteristic,
    mouse_char: GattLocalCharacteristic,
    consumer_char: GattLocalCharacteristic,
    _protocol_mode: Arc<Mutex<u8>>,
    last_kb: Arc<Mutex<Vec<u8>>>,
    last_mouse: Arc<Mutex<Vec<u8>>>,
    last_consumer: Arc<Mutex<Vec<u8>>>,
}

async fn create_provider(uuid: u16) -> windows::core::Result<GattServiceProvider> {
    let res = GattServiceProvider::CreateAsync(uuid16(uuid))?.await?;
    Ok(res.ServiceProvider()?)
}

fn attach_report_handlers(
    ch: &GattLocalCharacteristic,
    last_val: Arc<Mutex<Vec<u8>>>,
    snapshot: Arc<Mutex<BleSnapshot>>,
) -> windows::core::Result<()> {
    let lv = Arc::clone(&last_val);
    let _ = ch.ReadRequested(&TypedEventHandler::new(
        move |_sender, args: windows::core::Ref<windows::Devices::Bluetooth::GenericAttributeProfile::GattReadRequestedEventArgs>| {
            if let Some(args) = args.as_ref() {
                if let Ok(def) = args.GetDeferral() {
                    if let Ok(req) = args.GetRequestAsync() {
                        let data = lv.lock().unwrap().clone();
                        if let Ok(req) = req.join() {
                            if let Ok(buf) = bytes_to_ibuffer(&data) {
                                let _ = req.RespondWithValue(&buf);
                            }
                        }
                    }
                    let _ = def.Complete();
                }
            }
            Ok(())
        },
    ))?;

    let _ = ch.SubscribedClientsChanged(&TypedEventHandler::new(
        move |sender: windows::core::Ref<GattLocalCharacteristic>, _| {
            if let Some(ch) = sender.as_ref() {
                if let Ok(clients) = ch.SubscribedClients() {
                    let count = clients.Size().unwrap_or(0) as usize;
                    let mut snap = snapshot.lock().unwrap();
                    snap.paired_clients = snap.paired_clients.max(count);
                    if count > 0 {
                        snap.status_text = "Connected to iPad (Encrypted HID)".into();
                    }
                }
            }
            Ok(())
        },
    ))?;
    Ok(())
}

async fn start_gatt(snapshot: Arc<Mutex<BleSnapshot>>) -> windows::core::Result<GattHolders> {
    let adapter = BluetoothAdapter::GetDefaultAsync()?.await?;
    if !adapter.IsLowEnergySupported()? || !adapter.IsPeripheralRoleSupported()? {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_NOTIMPL,
        ));
    }
    let radio = adapter.GetRadioAsync()?.await?;
    let is_on = radio.State()? == RadioState::On;
    {
        let mut s = snapshot.lock().unwrap();
        s.adapter_ok = true;
        s.radio_on = is_on;
        if !is_on {
            s.status_text = "Bluetooth is turned off in Windows Settings".into();
        }
    }

    let hid_provider = create_provider(HID_SERVICE_UUID).await?;
    let hid_service = hid_provider.Service()?;

    // Static HID Information + Report Map (with Report IDs 1, 2, 3)
    hid_service
        .CreateCharacteristicAsync(
            uuid16(HID_INFORMATION_UUID),
            &read_char_params(&HID_INFORMATION_VALUE, true)?,
        )?
        .await?;
    hid_service
        .CreateCharacteristicAsync(
            uuid16(REPORT_MAP_UUID),
            &read_char_params(REPORT_MAP_VALUE, true)?,
        )?
        .await?;

    // Protocol Mode (Report = 1)
    let proto_mode = Arc::new(Mutex::new(1u8));
    let pm_params = GattLocalCharacteristicParameters::new()?;
    pm_params.SetCharacteristicProperties(
        GattCharacteristicProperties::Read | GattCharacteristicProperties::WriteWithoutResponse,
    )?;
    pm_params.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    pm_params.SetWriteProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    let pm_char = hid_service
        .CreateCharacteristicAsync(uuid16(PROTOCOL_MODE_UUID), &pm_params)?
        .await?
        .Characteristic()?;
    let pm_r = Arc::clone(&proto_mode);
    let _ = pm_char.ReadRequested(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::Devices::Bluetooth::GenericAttributeProfile::GattReadRequestedEventArgs>| {
        if let Some(args) = args.as_ref() {
            if let Ok(def) = args.GetDeferral() {
                if let Ok(req) = args.GetRequestAsync().and_then(|op| op.join()) {
                    let v = [*pm_r.lock().unwrap()];
                    if let Ok(buf) = bytes_to_ibuffer(&v) {
                        let _ = req.RespondWithValue(&buf);
                    }
                }
                let _ = def.Complete();
            }
        }
        Ok(())
    }))?;
    let pm_w = Arc::clone(&proto_mode);
    let _ = pm_char.WriteRequested(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::Devices::Bluetooth::GenericAttributeProfile::GattWriteRequestedEventArgs>| {
        if let Some(args) = args.as_ref() {
            if let Ok(def) = args.GetDeferral() {
                if let Ok(req) = args.GetRequestAsync().and_then(|op| op.join()) {
                    if let Ok(val) = req.Value() {
                        if val.Length().unwrap_or(0) > 0 {
                            if let Ok(reader) = windows::Storage::Streams::DataReader::FromBuffer(&val) {
                                if let Ok(b) = reader.ReadByte() {
                                    *pm_w.lock().unwrap() = b;
                                }
                            }
                        }
                    }
                    let _ = req.Respond();
                }
                let _ = def.Complete();
            }
        }
        Ok(())
    }))?;

    // HID Control Point
    let cp_params = GattLocalCharacteristicParameters::new()?;
    cp_params.SetCharacteristicProperties(GattCharacteristicProperties::WriteWithoutResponse)?;
    cp_params.SetWriteProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    hid_service
        .CreateCharacteristicAsync(uuid16(HID_CONTROL_POINT_UUID), &cp_params)?
        .await?;

    // Report 1: Keyboard (8 bytes)
    let kb_char = hid_service
        .CreateCharacteristicAsync(uuid16(REPORT_UUID), &input_report_params()?)?
        .await?
        .Characteristic()?;
    kb_char
        .CreateDescriptorAsync(uuid16(REPORT_REFERENCE_UUID), &report_ref_params(1, 1)?)?
        .await?;
    let last_kb = Arc::new(Mutex::new(vec![0u8; 8]));
    attach_report_handlers(&kb_char, Arc::clone(&last_kb), Arc::clone(&snapshot))?;

    // Keyboard Output Report (LEDs, 1 byte)
    let led_params = GattLocalCharacteristicParameters::new()?;
    led_params.SetCharacteristicProperties(
        GattCharacteristicProperties::Read
            | GattCharacteristicProperties::Write
            | GattCharacteristicProperties::WriteWithoutResponse,
    )?;
    led_params.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    led_params.SetWriteProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    let led_char = hid_service
        .CreateCharacteristicAsync(uuid16(REPORT_UUID), &led_params)?
        .await?
        .Characteristic()?;
    led_char
        .CreateDescriptorAsync(uuid16(REPORT_REFERENCE_UUID), &report_ref_params(1, 2)?)?
        .await?;

    // Report 2: Mouse (7 bytes)
    let mouse_char = hid_service
        .CreateCharacteristicAsync(uuid16(REPORT_UUID), &input_report_params()?)?
        .await?
        .Characteristic()?;
    mouse_char
        .CreateDescriptorAsync(uuid16(REPORT_REFERENCE_UUID), &report_ref_params(2, 1)?)?
        .await?;
    let last_mouse = Arc::new(Mutex::new(vec![0u8; 7]));
    attach_report_handlers(&mouse_char, Arc::clone(&last_mouse), Arc::clone(&snapshot))?;

    // Report 3: Consumer Control (1 byte: Vol+, Vol-, Mute, Play/Pause, Next, Prev, AC Home, AC Search)
    let consumer_char = hid_service
        .CreateCharacteristicAsync(uuid16(REPORT_UUID), &input_report_params()?)?
        .await?
        .Characteristic()?;
    consumer_char
        .CreateDescriptorAsync(uuid16(REPORT_REFERENCE_UUID), &report_ref_params(3, 1)?)?
        .await?;
    let last_consumer = Arc::new(Mutex::new(vec![0u8; 1]));
    attach_report_handlers(
        &consumer_char,
        Arc::clone(&last_consumer),
        Arc::clone(&snapshot),
    )?;

    // Battery Service (0x180F)
    let batt_provider = match create_provider(BATTERY_SERVICE_UUID).await {
        Ok(bp) => {
            if let Ok(bs) = bp.Service() {
                if let Ok(p) = read_char_params(&[100u8], false) {
                    if let Ok(op) = bs.CreateCharacteristicAsync(uuid16(BATTERY_LEVEL_UUID), &p) {
                        let _ = op.await;
                    }
                }
            }
            let adv = GattServiceProviderAdvertisingParameters::new()?;
            let _ = adv.SetIsConnectable(true);
            let _ = adv.SetIsDiscoverable(false);
            let _ = bp.StartAdvertisingWithParameters(&adv);
            Some(bp)
        }
        Err(_) => None,
    };

    // Device Information Service (0x180A) advertising Manufacturer/Model = "EEAAO"
    let dis_provider = match create_provider(DEVICE_INFO_SERVICE_UUID).await {
        Ok(dp) => {
            if let Ok(ds) = dp.Service() {
                if let Ok(p) = read_char_params(b"EEAAO", false) {
                    if let Ok(op) = ds.CreateCharacteristicAsync(uuid16(MANUFACTURER_NAME_UUID), &p) {
                        let _ = op.await;
                    }
                }
                if let Ok(p) = read_char_params(b"EEAAO HID Hub", false) {
                    if let Ok(op) = ds.CreateCharacteristicAsync(uuid16(MODEL_NUMBER_UUID), &p) {
                        let _ = op.await;
                    }
                }
                // PnP ID: Vendor Source=0x02 (USB), Vendor=0x05AC (generic/custom), Product=0xEE01, Version=0x0100
                if let Ok(p) = read_char_params(&[0x02, 0xAC, 0x05, 0x01, 0xEE, 0x00, 0x01], false) {
                    if let Ok(op) = ds.CreateCharacteristicAsync(uuid16(PNP_ID_UUID), &p) {
                        let _ = op.await;
                    }
                }
            }
            let adv = GattServiceProviderAdvertisingParameters::new()?;
            let _ = adv.SetIsConnectable(true);
            let _ = adv.SetIsDiscoverable(false);
            let _ = dp.StartAdvertisingWithParameters(&adv);
            Some(dp)
        }
        Err(_) => None,
    };

    // Start advertising HID 0x1812
    let adv_params = GattServiceProviderAdvertisingParameters::new()?;
    adv_params.SetIsConnectable(true)?;
    adv_params.SetIsDiscoverable(true)?;
    let snap_adv = Arc::clone(&snapshot);
    let _ = hid_provider.AdvertisementStatusChanged(&TypedEventHandler::new(
        move |sender: windows::core::Ref<GattServiceProvider>, _| {
            if let Some(p) = sender.as_ref() {
                if let Ok(st) = p.AdvertisementStatus() {
                    let mut s = snap_adv.lock().unwrap();
                    s.advertising = st == GattServiceProviderAdvertisementStatus::Started;
                    if s.advertising && s.paired_clients == 0 {
                        s.status_text = "Ready to pair in iPad Bluetooth settings".into();
                    }
                }
            }
            Ok(())
        },
    ))?;
    hid_provider.StartAdvertisingWithParameters(&adv_params)?;
    let initial_adv_ok = hid_provider
        .AdvertisementStatus()
        .map(|st| st == GattServiceProviderAdvertisementStatus::Started)
        .unwrap_or(false);

    // Attempt optional companion Local Name advertisement ("EEAAO") if Windows radio allows it.
    let name_publisher = try_start_name_advertiser("EEAAO");
    {
        let mut s = snapshot.lock().unwrap();
        s.advertising = initial_adv_ok;
        s.custom_adv_active = name_publisher.is_some();
        if initial_adv_ok {
            s.status_text = "Ready — tap PC name on iPad Bluetooth Settings to connect".into();
        } else {
            s.status_text = "Starting Bluetooth HID advertising...".into();
        }
    }

    let _ = Buffer::Create(0);
    Ok(GattHolders {
        _hid_provider: hid_provider,
        _batt_provider: batt_provider,
        _dis_provider: dis_provider,
        _name_publisher: name_publisher,
        kb_char,
        mouse_char,
        consumer_char,
        _protocol_mode: proto_mode,
        last_kb,
        last_mouse,
        last_consumer,
    })
}

fn try_start_name_advertiser(name: &str) -> Option<BluetoothLEAdvertisementPublisher> {
    // Windows rejects raw Complete Local Name (0x09) on most builds, so keep this strictly best-effort.
    let pub_obj = BluetoothLEAdvertisementPublisher::new().ok()?;
    let adv = pub_obj.Advertisement().ok()?;
    // 0x08 = Shortened Local Name (sometimes accepted where 0x09 is blocked)
    if let Ok(buf) = bytes_to_ibuffer(name.as_bytes()) {
        if let Ok(sec) = BluetoothLEAdvertisementDataSection::Create(0x08, &buf) {
            if adv.DataSections().ok()?.Append(&sec).is_ok() {
                if pub_obj.Start().is_ok() {
                    return Some(pub_obj);
                }
            }
        }
    }
    let _ = adv.SetLocalName(&HSTRING::from(name));
    pub_obj.Start().ok().map(|()| pub_obj)
}

pub fn spawn_ble_hid(rt: &tokio::runtime::Handle) -> BleHidHandle {
    let (tx, mut rx) = mpsc::unbounded_channel::<HidFrame>();
    let snapshot = Arc::new(Mutex::new(BleSnapshot::default()));
    let stop = Arc::new(AtomicBool::new(false));

    let snap_task = Arc::clone(&snapshot);
    let stop_task = Arc::clone(&stop);

    rt.spawn(async move {
        let holders = match start_gatt(Arc::clone(&snap_task)).await {
            Ok(h) => h,
            Err(e) => {
                let mut s = snap_task.lock().unwrap();
                s.last_error = Some(format!("Bluetooth HID init error: {e}"));
                s.status_text = "Bluetooth LE HID unavailable".into();
                return;
            }
        };

        async fn send_gatt_notify(ch: &GattLocalCharacteristic, bytes: &[u8]) {
            let has_sub = ch
                .SubscribedClients()
                .ok()
                .and_then(|c| c.Size().ok())
                .unwrap_or(0)
                > 0;
            if !has_sub {
                return;
            }
            let maybe_op = bytes_to_ibuffer(bytes)
                .and_then(|buf| ch.NotifyValueAsync(&buf))
                .ok();
            if let Some(op) = maybe_op {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(75), op).await;
            }
        }

        enum PacedAction {
            ConsumerTap(u8),
            TypeText(String),
        }

        let (paced_tx, mut paced_rx) = mpsc::unbounded_channel::<PacedAction>();
        let consumer_ch = holders.consumer_char.clone();
        let kb_ch_paced = holders.kb_char.clone();
        let last_cons = Arc::clone(&holders.last_consumer);
        let last_kb_paced = Arc::clone(&holders.last_kb);
        let tap_stop = Arc::clone(&stop_task);
        tokio::spawn(async move {
            while let Some(act) = paced_rx.recv().await {
                if tap_stop.load(Ordering::SeqCst) {
                    break;
                }
                match act {
                    PacedAction::ConsumerTap(mask) => {
                        *last_cons.lock().unwrap() = vec![mask];
                        send_gatt_notify(&consumer_ch, &[mask]).await;
                        tokio::time::sleep(std::time::Duration::from_millis(22)).await;
                        *last_cons.lock().unwrap() = vec![0];
                        send_gatt_notify(&consumer_ch, &[0]).await;
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                    PacedAction::TypeText(text) => {
                        // Short settle lets physical Alt/Ctrl release quarantine cleanly
                        tokio::time::sleep(std::time::Duration::from_millis(28)).await;
                        let rel = KeyboardReport::release_all();
                        *last_kb_paced.lock().unwrap() = rel.to_vec();
                        send_gatt_notify(&kb_ch_paced, &rel).await;
                        tokio::time::sleep(std::time::Duration::from_millis(6)).await;
                        let mut prev_report: Option<(u8, u8)> = None;
                        for ch in text.chars() {
                            if tap_stop.load(Ordering::SeqCst) {
                                break;
                            }
                            if let Some((mods, usage)) = char_to_hid(ch) {
                                // Extra gap only when repeating identical consecutive key
                                if prev_report == Some((mods, usage)) {
                                    tokio::time::sleep(std::time::Duration::from_millis(6)).await;
                                }
                                prev_report = Some((mods, usage));
                                let down = KeyboardReport::build(mods, &[usage]);
                                *last_kb_paced.lock().unwrap() = down.to_vec();
                                send_gatt_notify(&kb_ch_paced, &down).await;
                                tokio::time::sleep(std::time::Duration::from_millis(4)).await;
                                *last_kb_paced.lock().unwrap() = rel.to_vec();
                                send_gatt_notify(&kb_ch_paced, &rel).await;
                                tokio::time::sleep(std::time::Duration::from_millis(4)).await;
                            }
                        }
                    }
                }
            }
        });

        let poll_snapshot = |holders: &GattHolders, snap_task: &Arc<Mutex<BleSnapshot>>| {
            let c_kb = holders
                .kb_char
                .SubscribedClients()
                .ok()
                .and_then(|c| c.Size().ok())
                .unwrap_or(0) as usize;
            let c_ms = holders
                .mouse_char
                .SubscribedClients()
                .ok()
                .and_then(|c| c.Size().ok())
                .unwrap_or(0) as usize;
            let c_cs = holders
                .consumer_char
                .SubscribedClients()
                .ok()
                .and_then(|c| c.Size().ok())
                .unwrap_or(0) as usize;
            let count = c_kb.max(c_ms).max(c_cs);
            let adv_now = holders
                ._hid_provider
                .AdvertisementStatus()
                .map(|st| st == GattServiceProviderAdvertisementStatus::Started)
                .unwrap_or(false);
            let mut s = snap_task.lock().unwrap();
            s.advertising = adv_now;
            s.paired_clients = count;
            if count > 0 {
                s.status_text = "Connected to iPad (Encrypted HID + Media)".into();
            } else if adv_now {
                s.status_text = "Waiting for iPad (tap PC name in iPad Bluetooth Settings)".into();
            }
        };

        let mut poll_tick = tokio::time::interval(std::time::Duration::from_millis(1200));
        let mut last_poll = std::time::Instant::now();
        let mut pending_frame: Option<HidFrame> = None;
        loop {
            if stop_task.load(Ordering::SeqCst) {
                break;
            }
            if last_poll.elapsed() >= std::time::Duration::from_millis(1200) {
                poll_snapshot(&holders, &snap_task);
                last_poll = std::time::Instant::now();
            }
            let frame = if let Some(p) = pending_frame.take() {
                p
            } else {
                tokio::select! {
                    _ = poll_tick.tick() => {
                        poll_snapshot(&holders, &snap_task);
                        last_poll = std::time::Instant::now();
                        continue;
                    }
                    maybe_frame = rx.recv() => {
                        let Some(f) = maybe_frame else { break; };
                        f
                    }
                }
            };
            match frame {
                HidFrame::Keyboard(bytes) => {
                    *holders.last_kb.lock().unwrap() = bytes.to_vec();
                    send_gatt_notify(&holders.kb_char, &bytes).await;
                }
                HidFrame::Mouse(mut bytes) => {
                    while let Ok(nxt) = rx.try_recv() {
                        match nxt {
                            HidFrame::Mouse(b2) => {
                                if let Some(merged) = MouseReport::coalesce(bytes, b2) {
                                    bytes = merged;
                                } else {
                                    pending_frame = Some(HidFrame::Mouse(b2));
                                    break;
                                }
                            }
                            other => {
                                pending_frame = Some(other);
                                break;
                            }
                        }
                    }
                    *holders.last_mouse.lock().unwrap() = bytes.to_vec();
                    send_gatt_notify(&holders.mouse_char, &bytes).await;
                }
                HidFrame::Consumer(bytes) => {
                    *holders.last_consumer.lock().unwrap() = bytes.to_vec();
                    send_gatt_notify(&holders.consumer_char, &bytes).await;
                }
                HidFrame::ConsumerTap(mask) => {
                    let _ = paced_tx.send(PacedAction::ConsumerTap(mask));
                }
                HidFrame::TypeText(text) => {
                    let _ = paced_tx.send(PacedAction::TypeText(text));
                }
            }
        }
        let _ = holders._hid_provider.StopAdvertising();
        if let Some(p) = &holders._batt_provider {
            let _ = p.StopAdvertising();
        }
        if let Some(p) = &holders._dis_provider {
            let _ = p.StopAdvertising();
        }
        if let Some(p) = &holders._name_publisher {
            let _ = p.Stop();
        }
    });

    BleHidHandle { tx, snapshot, stop }
}
} // mod win_ble

#[cfg(target_os = "windows")]
pub use win_ble::spawn_ble_hid;

#[cfg(not(target_os = "windows"))]
pub fn spawn_ble_hid(_rt: &tokio::runtime::Handle) -> BleHidHandle {
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut s = BleSnapshot::default();
    s.status_text = "Windows BLE HID runs on Windows Host (BlueZ Linux comes in M3)".into();
    BleHidHandle {
        tx,
        snapshot: Arc::new(Mutex::new(s)),
        stop: Arc::new(AtomicBool::new(false)),
    }
}
