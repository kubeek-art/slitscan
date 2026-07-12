
/*
 * test-moteur.ino
 *
 * 45° rotation of a NEMA17 driven by a DRV8825 on an ESP32 DevKit V1.
 *
 * Assumptions:
 *   - Standard NEMA17: 200 steps/rev (1.8°/step)
 *   - MS1, MS2, MS3 of the DRV8825 are all HIGH (jumpers on the PCB)
 *     -> 1/32 microstepping -> 6400 microsteps per revolution
 *   - 45° = 6400 × 45/360 = 800 microsteps
 *
 * ESP32 <-> DRV8825 wiring:
 *   GPIO25 ---- STEP
 *   GPIO26 ---- DIR
 *   GPIO27 ---- EN     (LOW = driver enabled)
 *   GND    ---- logic GND
 *
 *   RESET and SLEEP are already wired HIGH on the board
 *   (RST<->SLP jumper to VCC, or hardware pull-up).
 *
 *   VMOT (12-24 V) --- motor supply + 100 µF cap across the terminals
 *   A1/A2/B1/B2  ---- NEMA17 coils
 *
 * The sketch does a forward move (45° CW) then a return (45° CCW) in a loop.
 */

const uint8_t STEP_PIN  = 25;
const uint8_t DIR_PIN   = 26;
const uint8_t EN_PIN    = 27;

// Must match the physical state of the DRV8825 MS1/MS2/MS3 pins.
// MS1=MS2=MS3=HIGH -> 1/32 -> MICROSTEP = 32.
// MS1=MS2=MS3=LOW  -> full step -> MICROSTEP = 1.
const uint16_t FULL_STEPS_PER_REV = 200;     // NEMA17 1.8°
const uint8_t  MICROSTEP          = 32;
const uint32_t STEPS_PER_REV      = FULL_STEPS_PER_REV * MICROSTEP;  // 6400

// Half-period of a STEP pulse in µs (HIGH then LOW for this duration).
const uint16_t STEP_HALF_PERIOD_US = 1000;


// relay
const uint8_t RELAY_PIN = 13;
const bool RELAY_ACTIVE_LOW = true;
inline void relayOn()  { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? LOW  : HIGH); }
inline void relayOff() { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? HIGH : LOW);  }


const uint32_t PAUSE_MS = 2000;
const uint32_t PAUSE_PHOTO_MS = 400;

uint32_t STEP_COUNTER = 0;

uint32_t stepsForAngle(float degrees) {
  return (uint32_t)((degrees / 360.0f) * STEPS_PER_REV + 0.5f);
}

void stepN(uint32_t n) {
  for (uint32_t i = 0; i < n; i++) {
    digitalWrite(STEP_PIN, HIGH);
    delayMicroseconds(STEP_HALF_PERIOD_US);
    digitalWrite(STEP_PIN, LOW);
    delayMicroseconds(STEP_HALF_PERIOD_US);
  }
}

void setup() {
  Serial.begin(115200);
  delay(200);
  Serial.println();
  Serial.println("=== test-moteur: DRV8825 1/32 on ESP32 ===");
  Serial.printf("Steps per rev: %lu - steps for 45°: %lu\n",
                (unsigned long)STEPS_PER_REV,
                (unsigned long)stepsForAngle(45.0f));

  pinMode(STEP_PIN, OUTPUT);
  pinMode(DIR_PIN,  OUTPUT);
  pinMode(EN_PIN,   OUTPUT);

  digitalWrite(STEP_PIN, LOW);
  delay(2);                       // let the charge pump come up (~1 ms)
  digitalWrite(EN_PIN,   LOW);    // enable the driver
}

void loop() {

  while (STEP_COUNTER < STEPS_PER_REV) {
    Serial.println("[motor] 1 step");
    digitalWrite(DIR_PIN, HIGH);
    //step
    digitalWrite(STEP_PIN, HIGH);
    delayMicroseconds(STEP_HALF_PERIOD_US);
    digitalWrite(STEP_PIN, LOW);
    delayMicroseconds(STEP_HALF_PERIOD_US);
    STEP_COUNTER++;
    delay(PAUSE_MS);
  )


}
