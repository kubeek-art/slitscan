/*
 * test-moteur2.ino
 *
 * 45° rotation of a NEMA17 driven by a DRV8825 on an ESP32 DevKit V1,
 * version based on the AccelStepper library (clean accel/decel ramps).
 *
 * Required library: AccelStepper (Mike McCauley).
 *   Install: Tools -> Manage Libraries -> "AccelStepper".
 *
 * Note: the native Arduino Stepper.h library is NOT suited to a STEP/DIR
 * driver like the DRV8825 (it drives 4 wires directly via an H-bridge).
 *
 * Assumptions:
 *   - NEMA17 200 steps/rev (1.8°/step).
 *   - MS1=MS2=MS3=HIGH on the DRV8825 -> 1/32 microstepping -> 6400 µsteps/rev.
 *   - 45° -> 800 microsteps.
 *
 * ESP32 <-> DRV8825 wiring:
 *   GPIO25 ---- STEP
 *   GPIO26 ---- DIR
 *   GPIO27 ---- EN     (LOW = driver enabled)
 *   RESET and SLEEP already wired HIGH on the board.
 *   GND    ---- logic GND
 *   VMOT (12-24 V) + 100 µF cap
 *   A1/A2/B1/B2 ---- NEMA17 coils
 */

#include <AccelStepper.h>

const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;

const uint16_t FULL_STEPS_PER_REV = 200;
const uint8_t  MICROSTEP          = 32;     // MS1=MS2=MS3=HIGH
const long     STEPS_PER_REV      = (long)FULL_STEPS_PER_REV * MICROSTEP; // 6400

// Cruise speed (µsteps/s) and acceleration (µsteps/s²).
// 1600 µsteps/s -> 1 rev in 4 s -> 45° in 0.5 s at constant speed,
// a bit more in practice because of the ramp.
const float MAX_SPEED    = 1600.0f;
const float ACCELERATION = 1600.0f;

// relay
const uint8_t RELAY_PIN = 13;
const bool RELAY_ACTIVE_LOW = true;
inline void relayOn()  { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? LOW  : HIGH); }
inline void relayOff() { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? HIGH : LOW);  }


const uint32_t PAUSE_MS = 2000;
const uint32_t PAUSE_PHOTO_MS = 400;

AccelStepper stepper(AccelStepper::DRIVER, STEP_PIN, DIR_PIN);

long stepsForAngle(float degrees) {
  return (long)((degrees / 360.0f) * STEPS_PER_REV + 0.5f);
}

void setup() {
  Serial.begin(115200);
  delay(200);
  Serial.println();
  Serial.println("=== test-moteur2: DRV8825 + AccelStepper ===");
  Serial.printf("Steps per rev: %ld - steps for 45°: %ld\n",
                STEPS_PER_REV, stepsForAngle(45.0f));

  pinMode(EN_PIN, OUTPUT);
  delay(2);                     // charge pump
  digitalWrite(EN_PIN, LOW);    // enable the driver

  stepper.setMaxSpeed(MAX_SPEED);
  stepper.setAcceleration(ACCELERATION);
  stepper.setCurrentPosition(0);

  pinMode(RELAY_PIN, OUTPUT);
  relayOff();
}

void runToTargetBlocking(long target) {
  stepper.moveTo(target);
  while (stepper.distanceToGo() != 0) {
    stepper.run();
  }
}

void loop() {
  const long steps = stepsForAngle(0.1f);

  Serial.println("[motor] +0.1° (CW)");
  runToTargetBlocking(stepper.currentPosition() + steps);
  delay(PAUSE_MS);
  relayOn();
  Serial.println("Photo");
  delay(PAUSE_PHOTO_MS);

  relayOff();


}
