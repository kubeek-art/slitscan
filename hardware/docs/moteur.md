# Motor Y09-43D1-0040 — usage sheet and Vref tuning

Documentation of the stepper motor used in this project and the procedure for setting the current on a DRV8825-type driver (see `docs/driver.md`) or A4988.

---

## 1. Motor identification

Silkscreen markings read from the label:

| Field                | Value                                        |
|----------------------|----------------------------------------------|
| Reference            | **Y09-43D1-0040**                            |
| Manufacturer         | Shimano Kenshi Co Ltd, China (probably **Shinano Kenshi** — Japanese motor manufacturer, factory marking in China) |
| Step angle           | **1.8°/step** → 200 steps/turn               |
| Coil resistance      | **2.7 Ω per phase**                          |
| Additional marking   | **13390G** (probably a batch ref. or torque in g·cm) |
| Official datasheet   | not provided                                 |

> The Y09-43D1 format is NEMA17 compatible (42 × 42 mm flange) based on the usual dimensions of this Shinano Kenshi series.

### Estimated characteristics (in the absence of a datasheet)

Based on the coil resistance of 2.7 Ω and the industrial convention for NEMA17 motors used in chopper mode:

| Estimated parameter        | Conservative value | Typical value for 2.7 Ω    |
|----------------------------|-----------------|----------------------------|
| Rated current / phase      | ~1.0 – 1.5 A    | 1.5 – 1.7 A                |
| Rated voltage (R × I)      | ~2.7 – 4 V      | DC, coil alone             |
| Driver supply voltage VMOT | 12 – 24 V       | Stepper in chopper mode    |
| Coil inductance            | unknown (typ. 2 – 4 mH) |                  |

> ⚠️ **Without a datasheet, do not exceed 1.0 A per phase until the heating under real operation has been checked.**

---

## 2. Identifying the coils (without a datasheet)

The motor has **4 wires**. You must group the 2 wires of the same coil (pair **A**) and the 2 wires of the other (pair **B**) before wiring the DRV8825.

### Multimeter method (ohmmeter)

1. Disconnect the motor completely.
2. Multimeter in resistance mode (200 Ω range).
3. Test each pair of wires:
   - Between 2 wires of the **same coil**: resistance of **~2.7 Ω** (the labeled value).
   - Between 2 wires of **different coils**: open circuit (∞ or OL).
4. Note the 2 pairs. For example:
   - Red ↔ Blue: 2.7 Ω → coil **A** (A1 = Red, A2 = Blue)
   - Green ↔ Black: 2.7 Ω → coil **B** (B1 = Green, B2 = Black)
5. The A/B assignment is arbitrary; so is the direction (A1 vs A2). If the motor turns in the wrong direction, **swap the 2 wires of a single coil** (or invert DIR in the code).

### If the motor "vibrates without turning"

Classic symptom of incorrect coil pairing: a wire from A has been mixed up with a wire from B. Redo the ohmmeter measurement.

### "By hand" test method (alternative)

1. Join 2 wires together.
2. Turn the motor shaft by hand.
3. If you feel a marked **resistance / cogging**: these 2 wires belong to the same coil (short-circuited, braked by the back-EMF).
4. If it turns freely: these 2 wires are on different coils.

---

## 3. Calculating Vref for the DRV8825

### Formula

`Vref = I_max / 2`  (Pololu/StepStick standard, shunt resistances Rs = 0.1 Ω)

### Recommended targets for this motor

| Target current / phase | Vref | Safety level                 |
|-----------------------|------|------------------------------|
| **0.7 A**             | 0.35 V | Very conservative — first try |
| **1.0 A**             | 0.50 V | Recommended until the heating has been measured |
| **1.2 A**             | 0.60 V | OK if the motor stays warm during continuous operation |
| **1.5 A**             | 0.75 V | Conservative maximum without a datasheet |
| 2.0 A                 | 1.00 V | ⚠️ Thermal risk without a DRV8825 heatsink and without motor ventilation |

> **Recommended approach**: start at **0.5 V (1 A)**, run for 5 minutes, touch the motor. If it is warm (< 50 °C), you can go higher. If it is very hot or the DRV8825 is heating up too much, go back down.

### Heating rule

- Motor **warm (40–50 °C)**: OK, this is normal for a stepper in holding torque.
- Motor **hot (60–70 °C)**: upper limit, some neodymium magnets start to demagnetize above 80 °C.
- Motor **scorching (> 70 °C)**: reduce Vref immediately.
- DRV8825 **scorching after 1 min** without a heatsink: too much current, or not enough cooling.

---

## 4. Vref tuning procedure (DRV8825)

### Equipment

- Multimeter in DC voltage (2 V range).
- **Ceramic or plastic** screwdriver (a metal screwdriver on the potentiometer with VMOT connected can **destroy the driver** through a short circuit).

### Steps

1. **Disconnect everything.** In particular VMOT (motor supply 12–24 V) and the motor itself.
2. Power **only the logic**: ESP32/Arduino connected via USB → 3.3 V or 5 V on the driver's VDD.
3. **Black** probe of the multimeter on **GND** (any ground on the board).
4. **Red** probe on the **metal potentiometer screw** of the DRV8825 (the small blue pot).
5. Read the current voltage. Compare it to the target (e.g. 0.5 V for 1 A).
6. With the ceramic screwdriver, turn gently:
   - **clockwise** = current increases (Vref rises)
   - **counter-clockwise** = current decreases (Vref falls)
7. Adjust in small increments (≤ 1/8 turn between each measurement).
8. Once the value is reached, remove the multimeter.

### Check after tuning (safe)

1. Cut the logic (disconnect USB).
2. Connect the motor (4 wires A1/A2/B1/B2) to the driver.
3. Connect VMOT.
4. Reconnect the logic.
5. Run the sketch and verify: correct torque, no abnormal high-pitched noise, no overheating after 5 min.

---

## 5. Power-up / power-down order

### Power-up (to be respected)

```
1. Everything is disconnected.
2. Check the logic wiring ESP32 ↔ DRV8825 (STEP, DIR, EN, MS1-3, RST, SLP, GND).
3. Check the presence of the 100 µF capacitor between VMOT and GND, as close as possible to the DRV8825.
4. Connect the 4 motor wires (A1/A2/B1/B2) to the DRV8825 — driver POWERED OFF.
5. Connect VMOT (motor supply 12–24 V).               ← POWER supply first
6. Connect the ESP32 (USB or 5 V supply).             ← LOGIC last
7. The sketch starts, sets EN=LOW, the motor takes up torque.
```

### Power-down (to be respected)

```
1. Disconnect the logic (USB / ESP32 supply).
2. Cut VMOT (motor supply).
3. Only then, disconnect the motor if necessary.
```

### Golden rules

- ⛔ **Never connect/disconnect the motor** while VMOT is powered. The back-EMF of the cut coils blows the MOSFETs of the DRV8825 H-bridge.
- ⛔ **Never power VMOT without the 100 µF capacitor** in place.
- ⛔ **Never touch the Vref potentiometer screw** with a metal screwdriver while VMOT is connected.
- ✅ Motor supply **BEFORE** the logic: prevents the DRV8825 translator from starting in an undefined state.
- ✅ On ESP32 reset, EN floats → the module's internal pull-up keeps the driver disabled → motor with no torque, which is healthy.

---

## 6. Firmware-side control sequence

Recommended order in `setup()` (consistent with `arduino/test-moteur/test-moteur.ino`):

```cpp
1. pinMode OUTPUT for STEP, DIR, EN, RESET, SLEEP
2. digitalWrite(STEP, LOW)        // clean idle state
3. digitalWrite(RESET, HIGH)      // exit translator reset
4. digitalWrite(SLEEP, HIGH)      // wake up the charge pump
5. delay(2)                       // ~1 ms required for the charge pump
6. digitalWrite(DIR, ...)         // choose the direction BEFORE enabling
7. digitalWrite(EN, LOW)          // enable the current output
8. delay(1)                       // small delay before sending STEP
9. send the STEP pulses           // step loop
```

### Pause vs full stop

| Need                                       | Action                  | Consequence                                    |
|--------------------------------------------|-------------------------|------------------------------------------------|
| Short pause, keep the electrical position  | `EN = HIGH`             | Coils cut, motor free, translator OK           |
| Resume                                     | `EN = LOW`              | Torque restored, STEP can be sent              |
| Long stop, energy saving                   | `SLEEP = LOW`           | Everything off (charge pump, translator)       |
| Resume from SLEEP                          | `SLEEP = HIGH` + delay(1) | Wake up the charge pump before any STEP      |

---

## 7. First run — checklist

- [ ] Coils identified with the ohmmeter, A/B pairs noted (~2.7 Ω per pair)
- [ ] Motor ↔ DRV8825 wiring done with the motor **powered off**
- [ ] 100 µF capacitor present between VMOT and GND
- [ ] Vref set to **0.5 V** (target 1 A) — driver without VMOT during the measurement
- [ ] Microstepping configured (MS1/MS2/MS3 per `docs/driver.md` — currently HHH = 1/32)
- [ ] Power-up order respected: VMOT then logic
- [ ] Sketch `test-moteur.ino` loaded
- [ ] Check after 5 min: motor warm (not scorching), DRV8825 warm
- [ ] If the motor vibrates without turning → review the coil pairing
- [ ] If the direction is reversed → either invert DIR in the code, or swap 2 wires of a single coil
