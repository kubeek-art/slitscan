# Driving a NEMA17 — A4988 / DRV8825 / TMC2130 / TMC2208 / TMC2209

This document summarizes the operation of the **MS1 / MS2 / MS3** pins (or equivalents), the **complete pinout**, the **voltage/current ranges**, and the **ENABLE / RESET / SLEEP** control pins for the most common drivers used with a NEMA17 stepper motor.

> NEMA17 only refers to the size of the motor's mounting flange (1.7" × 1.7"), not its electrical characteristics. Most NEMA17s have **200 steps/rev** (1.8°/step) and a rated current between **0.4 A and 2 A per coil** depending on the model.

---

## 1. Microstepping principle

A stepper driver divides each mechanical step of the motor into **microsteps** by modulating the current in the two coils. The higher the resolution:

- smoother movement, less vibration / noise
- lower torque per microstep
- **more STEP pulses** are needed to complete one revolution (resolution × 200 steps/rev for a standard NEMA17)

The **MS1, MS2, MS3** pins (sometimes MS1/MS2 only, or CFG1/CFG2 on TMC) select this division factor. On most modules they are pulled to GND by internal pull-down resistors: left floating → low level → full step mode.

---

## 2. Common control pins: ENABLE, RESET, SLEEP, FAULT

These pins exist (with a few nuances) on **all** StepStick drivers (A4988, DRV8825, TMC21xx). Understanding them avoids 90% of "the motor won't turn" problems.

### ENABLE (`EN` / `ENN`)

- **Active low** on A4988, DRV8825, TMC2208, TMC2209, TMC2130 → pull to **GND** to enable the driver.
- On Arduino reset (pins in high-impedance INPUT), an internal **pull-up** (present on most modules) keeps the driver **disabled** by default → the motor has no holding torque and can be turned by hand.
- When ENABLE = HIGH, the driver cuts the coil current: energy savings, no heating, **but the motor loses its holding position** (no torque).
- On TMCs in UART/SPI mode, you can also disable via register (`TOFF=0`).

### RESET (A4988 / DRV8825 only)

- **Active low**. When pulled to GND, it resets the internal logic (translator) to the "home" position of the microstep cycle.
- **Must absolutely be HIGH** for the driver to work. No internal pull-up on most breakouts → if left floating, the driver stays stuck in reset.
- Common trick: **tie RESET to SLEEP** on the PCB (or with a jumper) to pull them both out of reset at the same time the driver is enabled. This is what most CNC v3 shields do.
- TMC2208/2209/2130 do **not** have a dedicated RESET pin (reset is done via cutting VDD or via UART/SPI).

### SLEEP (`SLP` / `nSLEEP`)

- **Active low**. At LOW → low-power mode (charge pump off, outputs disabled).
- Must be HIGH for normal operation.
- Wake-up takes ~1 ms (the time for the charge pump to come back up) → do not send STEP right afterwards.
- On TMC2208/2209/2130, no SLEEP pin (managed via `freewheel` / `pwr_down` in registers).

### FAULT (DRV8825) / DIAG (TMC22xx) / DIAG1 (TMC2130)

- Driver **output**, to be read as INPUT on the Arduino side.
- DRV8825: `nFAULT` goes LOW in case of overheating or overcurrent. Monitor on an interrupt.
- TMC2209/TMC2130: DIAG signals configurable conditions (StallGuard, thermal, pre-warning) → useful for **sensorless homing**.

### Summary table of idle logic levels

| Pin     | A4988 | DRV8825 | TMC2130 | TMC2208 | TMC2209 | State to operate      |
|---------|-------|---------|---------|---------|---------|-----------------------|
| ENABLE  | ✅    | ✅      | ✅      | ✅      | ✅      | LOW (active low)      |
| RESET   | ✅    | ✅      | —       | —       | —       | HIGH (else stuck)     |
| SLEEP   | ✅    | ✅      | —       | —       | —       | HIGH                  |
| FAULT   | —     | ✅ (out)| —       | —       | —       | read (LOW = fault)    |
| DIAG    | —     | —       | ✅      | —       | ✅      | read (UART config)    |

---

## 3. A4988 (Allegro)

3 configuration pins: **MS1, MS2, MS3**.

### Microstepping

| MS1 | MS2 | MS3 | Resolution     | Steps/rev (NEMA17 1.8°) |
|-----|-----|-----|----------------|------------------------|
| L   | L   | L   | Full step      | 200                    |
| H   | L   | L   | 1/2 step       | 400                    |
| L   | H   | L   | 1/4 step       | 800                    |
| H   | H   | L   | 1/8 step       | 1600                   |
| H   | H   | H   | 1/16 step      | 3200                   |

### StepStick / Pololu pinout (top view)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (power)
   MS2 ─┤ 3             14 ├── 2B  ─┐ coil B
   MS3 ─┤ 4             13 ├── 2A  ─┘
   RST ─┤ 5             12 ├── 1A  ─┐ coil A
   SLP ─┤ 6             11 ├── 1B  ─┘
  STEP ─┤ 7             10 ├── VDD  (3.3–5.5 V logic)
   DIR ─┤ 8              9 ├── GND  (logic)
        └──────────────────┘
```

### Electrical characteristics

| Parameter              | Value                        |
|------------------------|------------------------------|
| Logic voltage VDD      | **3.0 – 5.5 V**             |
| Motor voltage VMOT     | **8 – 35 V**                 |
| Max current / coil     | **2 A** (with heatsink + airflow), 1 A continuous without |
| Typical idle current   | ~10 mA                       |
| Max microstep          | 1/16                         |
| Max STEP frequency     | ~250 kHz                     |
| Thermal protection     | Yes (TSD ~165 °C)           |
| Short-circuit protection | Limited                    |

### Current setting (Vref)

- Formula: `Vref = Imax × 8 × Rs`
- Rs (sense resistors) typical on Pololu: **0.05 Ω** or **0.1 Ω** → check on the PCB (R050 or R100 silkscreen).
- For Rs = 0.1 Ω: `Vref ≈ 0.8 × Imax` (so Vref = 0.8 V → 1 A).
- Measure Vref between the potentiometer screw and GND, **driver powered with logic voltage but without VMOT**.

---

## 4. DRV8825 (Texas Instruments)

3 pins: **MODE0, MODE1, MODE2** (often still silkscreened MS1/MS2/MS3 on the breakouts, **but their table differs** from the A4988 — beware of drop-in replacements).

### Microstepping

| MODE0 (MS1) | MODE1 (MS2) | MODE2 (MS3) | Resolution  | Steps/rev |
|-------------|-------------|-------------|-------------|----------|
| L           | L           | L           | Full step   | 200      |
| H           | L           | L           | 1/2 step    | 400      |
| L           | H           | L           | 1/4 step    | 800      |
| H           | H           | L           | 1/8 step    | 1600     |
| L           | L           | H           | 1/16 step   | 3200     |
| H           | L           | H           | 1/32 step   | 6400     |
| L           | H           | H           | 1/32 step   | 6400     |
| H           | H           | H           | 1/32 step   | 6400     |

### StepStick pinout (top view, **pin-compatible A4988**)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (power)
   MS2 ─┤ 3             14 ├── B2  ─┐ coil B
   MS3 ─┤ 4             13 ├── B1  ─┘
   RST ─┤ 5             12 ├── A1  ─┐ coil A
   SLP ─┤ 6             11 ├── A2  ─┘
  STEP ─┤ 7             10 ├── FAULT (open-drain, pull-up to VDD required)
   DIR ─┤ 8              9 ├── GND  (logic)
        └──────────────────┘
```

> The DRV8825 has no separate VDD: the logic is powered internally, **but nFAULT (pin 10) comes out in place of VDD**. Add a 10 kΩ pull-up to 5 V if you read FAULT.

### Electrical characteristics

| Parameter              | Value                        |
|------------------------|------------------------------|
| Logic voltage          | **2.5 – 5.25 V**             |
| Motor voltage VMOT     | **8.2 – 45 V**               |
| Max current / coil     | **2.5 A** (with heatsink + airflow), 1.5 A continuous without |
| Max microstep          | 1/32                         |
| Max STEP frequency     | ~250 kHz                     |
| Current decay          | Mixed / Slow / Fast (auto)   |
| Protection             | OCP, TSD, UVLO, FAULT pin    |

### Current setting (Vref)

- Formula: `Vref = Imax / 2` (Rs = 0.1 Ω, standard Pololu/StepStick).
- For 1 A → Vref = **0.5 V**. For 1.5 A → Vref = **0.75 V**.
- ⚠️ **Redo the Vref setting if you replace an A4988 with a DRV8825**: the formula is different, otherwise the motor overheats or loses steps.

---

## 5. TMC2130 (Trinamic)

"High-end" driver older than the 22xx series, which uses **SPI** (not UART) for configuration. Pinout similar to the StepStick format but with additional pins (CS, SDI, SDO, SCK, DIAG0, DIAG1).

### Microstepping (CFG pins, standalone mode)

In standalone mode (without SPI), the **CFG1, CFG2, CFG3** pins define the resolution. On StepStick TMC2130 modules they are sometimes silkscreened MS1/MS2/MS3:

| CFG1 | CFG2 | STEP resolution | Steps/rev |
|------|------|-----------------|----------|
| GND  | GND  | 1/2 step        | 400      |
| VCC  | GND  | 1/4 step        | 800      |
| GND  | VCC  | 1/16 step       | 3200     |
| VCC  | VCC  | 1/4 step + interp 256 | 800 (smoothed) |

> In SPI mode (recommended) these pins are ignored and everything is configured by register:
> ```cpp
> driver.microsteps(16);   // 1, 2, 4, 8, 16, 32, 64, 128, 256
> ```

### StepStick TMC2130 SPI pinout (top view)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1/CFG1 ─┤ 2         15 ├── GND   (power)
   MS2/CFG2 ─┤ 3         14 ├── M2B  ─┐ coil B
   MS3/CFG3 ─┤ 4         13 ├── M2A  ─┘
   SDO  ─┤ 5             12 ├── M1A  ─┐ coil A
   SCK  ─┤ 6             11 ├── M1B  ─┘
  STEP ─┤ 7             10 ├── VIO  (3.3–5 V logic)
   DIR ─┤ 8              9 ├── GND  (logic)
        └──────────────────┘
       + side pins: CS (SPI chip select),
         SDI (MOSI), DIAG0, DIAG1
```

> ⚠️ The exact pinout varies by manufacturer (Watterott SilentStepStick TMC2130 vs FYSETC vs BIGTREETECH). On some versions, MS1/MS2/MS3 share pins with SDO/SCK/CS. **Always check the PCB**.

### Electrical characteristics

| Parameter              | Value                        |
|------------------------|------------------------------|
| Logic voltage VIO      | **3.3 – 5 V**                |
| Motor voltage VMOT     | **5.5 – 46 V**               |
| Max current / coil     | **1.2 A RMS** continuous (1.7 A peak), with heatsink |
| Hardware microstep     | up to **1/256**              |
| Interface              | SPI (4 wires) or Step/Dir + CFG |
| Silent modes           | StealthChop, SpreadCycle     |
| Diagnostics            | DIAG0, DIAG1 (StallGuard2)   |
| Protection             | OCP, TSD, UVLO, short-circuit |

### Current setting

- Via **potentiometer** (Vref) in standalone mode: `Irms ≈ Vref × 0.71` (typical Watterott formula, Rs=0.11 Ω). For 1 A RMS → Vref ≈ 1.4 V.
- Via **SPI** (recommended) with the TMCStepper library:
  ```cpp
  driver.rms_current(800);  // 800 mA RMS
  driver.microsteps(16);
  driver.en_pwm_mode(true); // StealthChop
  ```
- ⚠️ The TMC2130 heats up quickly at full load. Above 1 A RMS, plan for active cooling.

### Advantages vs TMC22xx

- More advanced registers (chopper, coolStep, dcStep).
- StallGuard2 (equivalent to StallGuard on the 2209).
- SPI is faster and more reliable than UART for frequent reconfigurations.
- **Drawbacks**: SPI uses more MCU pins (4 vs 1 for UART), the driver is more expensive, and the modules are less common today (the TMC2209 has largely replaced it).

---

## 6. TMC2208 / TMC2209 (Trinamic / Watterott / BIGTREETECH)

Architecture similar to the 2130 but with a **UART** interface (1 wire) instead of SPI. Internal **1/256 step sinusoidal** driving, silent **StealthChop** mode.

### TMC2208 — MS1 / MS2 pins

Only **2 pins** (no MS3). BIGTREETECH StepStick-type modules also have a UART jumper.

| MS1 | MS2 | STEP resolution | Steps/rev |
|-----|-----|-----------------|----------|
| L   | L   | 1/8 step        | 1600     |
| H   | L   | 1/2 step        | 400      |
| L   | H   | 1/4 step        | 800      |
| H   | H   | 1/16 step       | 3200     |

> Internally the motor always runs at 1/256 (interpolation `intpol=1` by default), but the number of STEP pulses required from the Arduino depends on this table.

### TMC2209 — MS1 / MS2 pins

Likewise 2 pins, **different table**:

| MS1 | MS2 | STEP resolution | Steps/rev |
|-----|-----|-----------------|----------|
| L   | L   | 1/8 step        | 1600     |
| H   | L   | 1/32 step       | 6400     |
| L   | H   | 1/64 step       | 12800    |
| H   | H   | 1/16 step       | 3200     |

> **Warning**: the TMC2209 table is not the same as the TMC2208 one. Check the exact datasheet for the module's revision (Watterott, Fysetc, BIGTREETECH may wire it differently).

### StepStick TMC2208/2209 pinout (top view)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (power)
   MS2 ─┤ 3             14 ├── M2B  ─┐ coil B
  PDN/UART ─┤ 4         13 ├── M2A  ─┘
  (2208) or
   SPRD ─┤ 4   (2209)
  DIAG ──┤ 5             12 ├── M1A  ─┐ coil A
  INDEX ─┤ 6             11 ├── M1B  ─┘
  STEP ──┤ 7             10 ├── VIO  (3.3–5 V logic)
   DIR ──┤ 8              9 ├── GND  (logic)
        └──────────────────┘
```

> On the TMC2209, pin 4 is **SPREAD** (chopper mode selection). On the TMC2208 it is **PDN_UART**, which also serves as UART TX/RX.
> The **DIAG** pin outputs an error or StallGuard signal (2209).

### UART mode

On the TMC2208/2209, MS1/MS2 also serve to set the **UART address** (TMC2209). In UART mode (via the TMCStepper library), you **ignore the MS pins** and configure the resolution by register:

```cpp
driver.begin();
driver.toff(5);
driver.rms_current(800);    // mA
driver.microsteps(16);
driver.en_spreadCycle(false); // StealthChop ON
```

### Electrical characteristics

| Parameter              | TMC2208           | TMC2209           |
|------------------------|-------------------|-------------------|
| Logic voltage VIO      | 3.3 – 5 V         | 3.3 – 5 V         |
| Motor voltage VMOT     | **5.5 – 36 V**    | **4.75 – 29 V**   |
| Max current / coil     | 1.2 A RMS / 2 A peak | **1.7 A RMS** / 2.8 A peak (better dissipated) |
| Hardware microstep     | 1/256 (interp.)   | 1/256 (interp.)   |
| Config interface       | UART 1 wire       | UART 1 wire + address |
| Silent modes           | StealthChop2      | StealthChop2      |
| Diagnostics            | DIAG (basic)      | DIAG + **StallGuard4** |

---

## 7. Quick summary table

| Driver   | MS pins | µstep max | VMOT       | Max coil I      | Logic    | I setting              | Config interface | Notes                         |
|----------|---------|-----------|------------|-----------------|----------|------------------------|------------------|-------------------------------|
| A4988    | 3       | 1/16      | 8–35 V     | 2 A peak        | 3–5.5 V  | Vref ≈ 0.8 × Imax      | Pins (MS1/2/3)   | Standard, noisy, cheap        |
| DRV8825  | 3       | 1/32      | 8.2–45 V   | 2.5 A peak      | 2.5–5.25 V | Vref ≈ Imax / 2      | Pins (MODE0/1/2) | Drop-in A4988 but **different table** + different Vref |
| TMC2130  | 3 (CFG) | 1/256     | 5.5–46 V   | 1.2 A RMS       | 3.3–5 V  | Vref or SPI            | **SPI**          | Silent, StallGuard2           |
| TMC2208  | 2       | 1/256     | 5.5–36 V   | 1.2 A RMS       | 3.3–5 V  | Vref or UART           | UART 1 wire      | Silent, no sensorless homing  |
| TMC2209  | 2       | 1/256     | 4.75–29 V  | **1.7 A RMS**   | 3.3–5 V  | Vref or UART           | UART 1 wire + addr| Silent + StallGuard4 (homing) |

---

## 8. Typical Arduino UNO wiring

Identical for classic Step/Dir drivers (apart from the MS pins):

```
Arduino                Driver
-------                ------
D2  ───────── STEP
D3  ───────── DIR
D4  ───────── ENABLE  (LOW = enabled)
D5  ───────── MS1 / CFG1
D6  ───────── MS2 / CFG2
D7  ───────── MS3 / CFG3      (A4988, DRV8825, TMC2130 standalone)
D8  ───────── RESET           (A4988 / DRV8825)  ─┐ or jumper RST↔SLP
D9  ───────── SLEEP           (A4988 / DRV8825)  ─┘ and pull to HIGH
5V  ───────── VDD / VIO
GND ───────── GND (logic)

Motor supply ───────── VMOT  (12–24 V typically for NEMA17)
                       GND   (common with Arduino GND)
100 µF capacitor between VMOT and GND (mandatory!)
Coils A1/A2 and B1/B2 ───── motor
```

### SPI wiring for TMC2130

```
Arduino UNO            TMC2130
-----------            -------
D10 ────────── CS       (chip select)
D11 ────────── SDI      (MOSI)
D12 ────────── SDO      (MISO)
D13 ────────── SCK
D2  ────────── STEP
D3  ────────── DIR
D4  ────────── EN       (LOW = active)
D9  ────────── DIAG1    (optional, StallGuard)
3.3V ───────── VIO
GND ────────── GND
```

### UART wiring for TMC2208/2209

```
Arduino UNO            TMC2209
-----------            -------
D2  ────────── STEP
D3  ────────── DIR
D4  ────────── EN
D7  ────────── PDN_UART (via 1 kΩ resistor — RX and TX share this wire)
                         + connect the Arduino's RX and TX via 1 kΩ each
D9  ────────── DIAG     (optional, StallGuard)
5V  ────────── VIO
GND ────────── GND
```

> ⚠️ **Always fit the 100 µF electrolytic capacitor** between VMOT and GND, as close as possible to the driver. Without it, voltage spikes destroy the H-bridge.
> ⚠️ **Never disconnect the motor from the driver while powered**: it creates a back-EMF that blows the output stage.
> ⚠️ **On the A4988/DRV8825**, do not forget to pull **RESET** and **SLEEP** to HIGH (or jumper them together), otherwise the driver stays silent with no visible error.

---

## 9. Minimal Arduino example (compatible A4988 / DRV8825)

```cpp
const uint8_t STEP_PIN   = 2;
const uint8_t DIR_PIN    = 3;
const uint8_t ENABLE_PIN = 4;
const uint8_t MS1_PIN    = 5;
const uint8_t MS2_PIN    = 6;
const uint8_t MS3_PIN    = 7;
const uint8_t RESET_PIN  = 8;
const uint8_t SLEEP_PIN  = 9;

void setMicrostepA4988(uint8_t denom) {
  // denom ∈ {1, 2, 4, 8, 16}
  switch (denom) {
    case 1:  digitalWrite(MS1_PIN, LOW);  digitalWrite(MS2_PIN, LOW);  digitalWrite(MS3_PIN, LOW);  break;
    case 2:  digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, LOW);  digitalWrite(MS3_PIN, LOW);  break;
    case 4:  digitalWrite(MS1_PIN, LOW);  digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, LOW);  break;
    case 8:  digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, LOW);  break;
    case 16: digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, HIGH); break;
  }
}

void setup() {
  pinMode(STEP_PIN,   OUTPUT);
  pinMode(DIR_PIN,    OUTPUT);
  pinMode(ENABLE_PIN, OUTPUT);
  pinMode(MS1_PIN,    OUTPUT);
  pinMode(MS2_PIN,    OUTPUT);
  pinMode(MS3_PIN,    OUTPUT);
  pinMode(RESET_PIN,  OUTPUT);
  pinMode(SLEEP_PIN,  OUTPUT);

  digitalWrite(RESET_PIN,  HIGH);  // exit reset
  digitalWrite(SLEEP_PIN,  HIGH);  // exit sleep
  digitalWrite(ENABLE_PIN, LOW);   // enable the driver
  digitalWrite(DIR_PIN,    HIGH);  // direction
  setMicrostepA4988(16);           // 1/16 → 3200 steps/rev
}

void loop() {
  digitalWrite(STEP_PIN, HIGH);
  delayMicroseconds(500);
  digitalWrite(STEP_PIN, LOW);
  delayMicroseconds(500);
}
```

### TMC2130 example over SPI (TMCStepper library)

```cpp
#include <TMCStepper.h>

#define EN_PIN    4
#define STEP_PIN  2
#define DIR_PIN   3
#define CS_PIN    10
#define R_SENSE   0.11f   // Watterott SilentStepStick TMC2130

TMC2130Stepper driver(CS_PIN, R_SENSE);

void setup() {
  pinMode(EN_PIN, OUTPUT);
  digitalWrite(EN_PIN, LOW);

  SPI.begin();
  driver.begin();
  driver.toff(5);
  driver.rms_current(800);   // 800 mA RMS
  driver.microsteps(16);
  driver.en_pwm_mode(true);  // StealthChop
}
```

For a real project, use **AccelStepper** (accel/decel ramps) or **TMCStepper** (SPI/UART config for the TMCs).

---

## 10. Choosing a driver for the slit-scanner

- **A4988**: OK for prototyping, but noisy and limited to 1/16. To be avoided if audio matters or if you want very slow, smooth motion (the coarse microstepping creates "jerks" visible to the camera at low speed).
- **DRV8825**: better resolution (1/32) and more available voltage, but still noisy. A good compromise if you need torque at higher voltage.
- **TMC2130**: silent, 1/256 interp., very fine SPI control, StallGuard2. Excellent for a demanding slit-scan — but uses 4 SPI pins.
- **TMC2208**: silent, very smooth motion, UART 1 wire → ideal for a slit-scan where the linear speed of the slit must be ultra-steady.
- **TMC2209**: recommended if you only have one driver to pick. Same motion quality as the 2208, more current (1.7 A RMS) + **StallGuard4** to do homing without a mechanical limit switch at start/end of travel.

For a slit-scanner, aim for a high effective resolution (≥ 1/16) to avoid visible steps in the image when the speed is low.
