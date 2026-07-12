# ESP32 DevKit V1 — datasheet and pinout

Documentation for the **ESP32 DevKit V1** board (30 or 38 pin model, based on the **ESP-WROOM-32** module), with wiring recommendations for a **relay module** and a **DRV8825** stepper driver.

---

## 1. General characteristics

| Parameter               | Value                                               |
|-------------------------|-----------------------------------------------------|
| MCU                     | Xtensa LX6 dual-core, up to **240 MHz**             |
| Flash                   | 4 MB (typical)                                      |
| SRAM                    | 520 KB                                              |
| Wi-Fi                   | 802.11 b/g/n (2.4 GHz)                              |
| Bluetooth               | BT 4.2 + BLE                                        |
| Total GPIO              | 34 (numbered GPIO0–GPIO39, but not all exposed)     |
| Exposed GPIO DevKit V1  | **25 usable** (out of the 30 or 38 pins)            |
| ADC                     | 18 channels, 12 bits (SAR ADC1 + ADC2)              |
| DAC                     | 2 × 8 bits (GPIO25, GPIO26)                         |
| Touch                   | 10 capacitive inputs                                |
| PWM (LEDC)              | 16 independent channels, configurable freq/resolution |
| UART / SPI / I²C / I²S  | Multiple instances, mappable to (almost) any pin    |
| Supply voltage          | **5 V** via USB or VIN pin ; **3.3 V** internally regulated |
| GPIO logic voltage      | **3.3 V** (⚠️ **NOT 5 V tolerant**)                |
| Max current per GPIO    | **40 mA** absolute, **20 mA** recommended           |
| Total current all GPIO  | ~200 mA combined                                    |
| 3.3V regulator current  | ~600 mA (depending on the DevKit's AMS1117)         |

---

## 2. DevKit V1 pinout (38 pins)

```
                     ┌──────────────┐
              EN ────┤ EN     GPIO23├──── MOSI / I2C-SDA possible
       (ADC1) GPIO36 ┤ VP     GPIO22├──── I2C-SCL (default)
       (ADC1) GPIO39 ┤ VN     GPIO1 ├──── TX0 (USB serial — avoid)
       (ADC1) GPIO34 ┤ 34     GPIO3 ├──── RX0 (USB serial — avoid)
       (ADC1) GPIO35 ┤ 35     GPIO21├──── I2C-SDA (default)
       (ADC1) GPIO32 ┤ 32     GND   ├──── GND
       (ADC1) GPIO33 ┤ 33     GPIO19├──── MISO
        (DAC) GPIO25 ┤ 25     GPIO18├──── SCK
        (DAC) GPIO26 ┤ 26     GPIO5 ├──── ⚠ strapping (HIGH at boot)
              GPIO27 ┤ 27     GPIO17├──── TX2
              GPIO14 ┤ 14     GPIO16├──── RX2
              GPIO12 ┤ 12     GPIO4 ├──── 
             GND ────┤ GND    GPIO0 ├──── ⚠ strapping (BOOT button)
              GPIO13 ┤ 13     GPIO2 ├──── ⚠ strapping + internal LED
            (Flash) D2 ┤ D2   GPIO15├──── ⚠ strapping
            (Flash) D3 ┤ D3   D1    ├──── (Flash — do not use)
            (Flash) CMD┤ CMD  D0    ├──── (Flash — do not use)
                  5V ──┤ 5V   CLK   ├──── (Flash — do not use)
                     └──────────────┘
```

> On the **30 pin** DevKit, GPIO9, GPIO10, GPIO11 (D2/D3/CMD) and GPIO6/7/8 are not brought out: this is intentional because they are **reserved for the internal flash** — **never** use them.

---

## 3. Pin classification

### ✅ Safe pins to use (input/output without precaution)

`GPIO4, GPIO13, GPIO14, GPIO16, GPIO17, GPIO18, GPIO19, GPIO21, GPIO22, GPIO23, GPIO25, GPIO26, GPIO27, GPIO32, GPIO33`

### ⚠️ "Strapping" pins (avoid unless you know what you're doing)

| GPIO | Role at boot                              | Risk                                    |
|------|-------------------------------------------|-----------------------------------------|
| 0    | Boot mode (0 = flash, 1 = run)            | If pulled to GND at boot → stays in flash mode |
| 2    | Must be LOW or floating at boot           | Pulling HIGH prevents startup           |
| 5    | Must be HIGH at boot                      | Pulling LOW disrupts boot               |
| 12   | Flash voltage selection (0 = 3.3 V, 1 = 1.8 V) | HIGH at boot can brick the flash     |
| 15   | Enables debug log at boot                 | LOW at boot suppresses the logs         |

> Rule: for the DRV8825 and a relay, **avoid these pins** — there are 15 safe GPIO available.

### ⛔ **input only** pins (no output possible)

`GPIO34, GPIO35, GPIO36 (VP), GPIO39 (VN)` — usable only as INPUT, no internal pull-up/pull-down. Ideal for analog inputs or sensors.

### ⛔ Pins reserved for the internal SPI flash

`GPIO6, GPIO7, GPIO8, GPIO9, GPIO10, GPIO11` — **never use**, even if exposed on some variants. Touching these pins crashes the board.

### 📡 ADC1 vs ADC2

- **ADC1** (`GPIO32, 33, 34, 35, 36, 39`): usable at any time.
- **ADC2** (`GPIO0, 2, 4, 12, 13, 14, 15, 25, 26, 27`): **disabled when Wi-Fi is active**. Prefer ADC1 if Wi-Fi is used.

---

## 4. Power supply

| Pin       | Description                                        |
|-----------|----------------------------------------------------|
| **VIN / 5V** | 5 V input (or output when powered via USB).     |
| **3V3**   | Output of the AMS1117 regulator (~600 mA max).     |
| **GND**   | Common ground. Several GND pins on the board.      |
| **EN**    | Hardware reset (active LOW). Pull to GND = reset.  |

> ⚠️ Do **not** power via 3.3V if already powering via USB.
> ⚠️ The DevKit's regulator is **fragile** (AMS1117) → do not draw more than ~500 mA. For a relay, power the relay module **separately from 5 V** (not via 3V3).

---

## 5. Driving a relay module

### Electrical recommendations

- A 5 V "SRD-05VDC type" relay draws **70 – 90 mA** on the coil → **do not power it via the 3V3 regulator** of the ESP32.
- The relay module has an IN input that only needs a logic signal → **3.3 V is enough** for most opto-isolated modules.
- Check whether the module is **active LOW** (the most common) or active HIGH. The majority of Chinese modules are **active LOW**: IN=0 → relay closed.
- For maximum isolation, choose a module **with opto-coupler** and power the module's VCC from external 5 V, keeping the "JD-VCC / VCC" jumper separate.

### Proposed wiring (1 relay)

```
ESP32                Relay module (1 opto channel)
-----                -----------------------------
GPIO13 ───────────── IN
5V (VIN) ─────────── VCC          (coil supply)
GND ──────────────── GND
                     │
                     ├── COM ─── (common line)
                     ├── NO  ─── (load to switch)
                     └── NC  ─── (unused)
```

> If the module has a **separable JD-VCC / VCC jumper**: remove the jumper, power **JD-VCC from 5 V** and **VCC from 3.3 V** (opto logic side). This fully isolates the coil ground from the ESP32 ground.

### Minimal code

```cpp
const uint8_t RELAY_PIN = 13;

void setup() {
  pinMode(RELAY_PIN, OUTPUT);
  digitalWrite(RELAY_PIN, HIGH);  // active LOW module: HIGH = open
}

void loop() {
  digitalWrite(RELAY_PIN, LOW);   // close
  delay(2000);
  digitalWrite(RELAY_PIN, HIGH);  // open
  delay(2000);
}
```

---

## 6. Driving a DRV8825

> See `docs/driver.md` for details on microstepping / Vref / DRV8825 MS table.

### ESP32-side specifics

- The DRV8825 operates at **2.5 – 5.25 V logic** → **the ESP32's 3.3 V is enough**, no level shifter needed.
- The DRV8825 supports STEP frequencies up to **250 kHz**. The ESP32 can generate these pulses via **LEDC (hardware PWM)** or **MCPWM** without loading the CPU.
- For accel/decel ramps, the **AccelStepper** library works, but for high resolutions + optimal smoothness, look at **FastAccelStepper** (uses the ESP32 hardware timers, up to 200 kHz STEP without jitter).

### Proposed wiring

| ESP32 GPIO | DRV8825 Pin | Notes                                                     |
|------------|-------------|-----------------------------------------------------------|
| GPIO25     | STEP        | Capable of hardware PWM (LEDC) — good choice for STEP     |
| GPIO26     | DIR         | Standard output                                           |
| GPIO27     | ENABLE      | Active LOW. Set LOW to enable the motor                   |
| GPIO14     | MS1         | Microstepping selection                                   |
| GPIO12     | MS2         | ⚠️ Strapping — **avoid**; replace with GPIO33            |
| GPIO33     | MS2         | (recommended in place of GPIO12)                          |
| GPIO32     | MS3         | Microstepping selection                                   |
| GPIO16     | RESET       | Pull HIGH at boot (otherwise the DRV stays in reset)      |
| GPIO17     | SLEEP       | Pull HIGH at boot (often RST↔SLP jumper on the PCB)      |
| GPIO34     | FAULT       | **Input only**, read the state (LOW = fault)              |
| 3V3        | VDD logic   | If a separate VDD pin — otherwise ignore (DRV8825 self-powered) |
| GND        | GND logic   | Common with the motor supply ground                       |

### Simplified schematic

```
ESP32                         DRV8825
-----                         -------
GPIO25 ─────────────────────── STEP
GPIO26 ─────────────────────── DIR
GPIO27 ─────────────────────── EN     (LOW = active)
GPIO14 ─────────────────────── MS1
GPIO33 ─────────────────────── MS2
GPIO32 ─────────────────────── MS3
GPIO16 ─────────────────────── RESET  (HIGH = run)
GPIO17 ─────────────────────── SLEEP  (HIGH = run)
GPIO34 ─────────────────────── FAULT  (input only)
GND ────────────────────────── GND (logic)

Motor supply 12–24 V ────────── VMOT
Supply GND ─────────────────── GND   (common with ESP32)
+ 100 µF cap between VMOT and GND (mandatory)
NEMA17 coils ───────────────── A1/A2/B1/B2
```

> Tip: if you have few pins available, you can **fix the microstepping in hardware** (jumpers MS1/MS2/MS3 to 3.3V or GND directly) and free up 3 GPIO. The DRV8825 does not need to change mode on the fly for most applications.

### Minimal code (LEDC for smooth STEP)

```cpp
const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;
const uint8_t RST_PIN  = 16;
const uint8_t SLP_PIN  = 17;

const uint8_t LEDC_CHANNEL = 0;
const uint8_t LEDC_RES     = 8;       // 8 bits
const uint32_t STEP_FREQ   = 2000;    // Hz → 2000 steps/s

void setup() {
  pinMode(DIR_PIN, OUTPUT);
  pinMode(EN_PIN,  OUTPUT);
  pinMode(RST_PIN, OUTPUT);
  pinMode(SLP_PIN, OUTPUT);

  digitalWrite(RST_PIN, HIGH);
  digitalWrite(SLP_PIN, HIGH);
  digitalWrite(EN_PIN,  LOW);   // enable driver
  digitalWrite(DIR_PIN, HIGH);

  ledcSetup(LEDC_CHANNEL, STEP_FREQ, LEDC_RES);
  ledcAttachPin(STEP_PIN, LEDC_CHANNEL);
  ledcWrite(LEDC_CHANNEL, 128); // 50% duty → continuous pulse train
}

void loop() {
  // To stop: ledcWrite(LEDC_CHANNEL, 0);
  // To change speed: ledcChangeFrequency(LEDC_CHANNEL, newHz, LEDC_RES);
}
```

---

## 7. Complete proposal: relay + DRV8825 on the same ESP32

Consistent allocation, avoiding strapping and input-only pins:

| Function        | GPIO       | Notes                                  |
|-----------------|------------|----------------------------------------|
| Relay IN        | **GPIO13** | Standard output, not strapping         |
| DRV8825 STEP    | **GPIO25** | DAC1 but also PWM/LEDC — OK here        |
| DRV8825 DIR     | **GPIO26** | DAC2 but also plain GPIO               |
| DRV8825 EN      | **GPIO27** | OK                                     |
| DRV8825 MS1     | **GPIO14** | OK                                     |
| DRV8825 MS2     | **GPIO33** | OK (ADC1 available if needed)          |
| DRV8825 MS3     | **GPIO32** | OK                                     |
| DRV8825 RESET   | **GPIO16** | OK                                     |
| DRV8825 SLEEP   | **GPIO17** | OK                                     |
| DRV8825 FAULT   | **GPIO34** | Input only (perfect for reading)       |
| (free — ADC sensor) | GPIO35, GPIO36, GPIO39 | Input only, ADC1   |
| (free — I²C OLED)    | GPIO21 (SDA) / GPIO22 (SCL) | Default I²C bus |
| (free — UART)        | GPIO16/17 → if not used as RST/SLP, otherwise UART2 |

> If you also want an I²C display or a sensor, GPIO21/22 remain available without touching this scheme.
> If you want to fix the microsteps in hardware (jumpers on the DRV8825 PCB): you free up **GPIO14, GPIO33, GPIO32** for something else (buttons, encoder, limit switches).

### Power supply note

- ESP32 and DRV8825 share **GND**.
- The DRV8825's VMOT is powered **separately** (12–24 V) — **not via the ESP32's 5 V**.
- The relay coil is powered by the ESP32's 5 V (VIN) if the USB provides enough current, otherwise a dedicated **external 5 V supply** for the relay.
- **Always connect the grounds together** (ESP32 GND, motor supply GND, relay supply GND).

---

## 8. Common pitfalls

- **Stuck boot**: a sensor or a relay that pulls GPIO0, 2, 12 or 15 into a state contrary to boot. Add a series resistor (1 kΩ) or change pin.
- **Corrupted flash**: having touched GPIO6–11. Reflashing the firmware will be necessary if the flash is damaged.
- **Reset when the motor starts**: a current spike that drops the 3.3V. Add a 470 µF capacitor near the DRV8825 AND a 10 µF near the ESP32. Ideally, power the ESP32 from a 5V source separate from the motor.
- **Wi-Fi crashes when reading ADC**: the reading is on ADC2. Migrate to ADC1 (GPIO32–39).
- **Motor "vibrates" without turning**: one of the coils is miswired — check the A1/A2 and B1/B2 pairing with an ohmmeter (the two wires of the same coil have a resistance of a few ohms between them).
