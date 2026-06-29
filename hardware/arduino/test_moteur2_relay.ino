/*
 * test-moteur2.ino
 *
 * Rotation de 45° d'un NEMA17 piloté par un DRV8825 sur ESP32 DevKit V1,
 * version basée sur la librairie AccelStepper (rampes accel/décel propres).
 *
 * Lib requise : AccelStepper (Mike McCauley).
 *   Installation : Tools → Manage Libraries → "AccelStepper".
 *
 * Note : la lib Stepper.h native Arduino n'est PAS adaptée à un driver
 * STEP/DIR comme le DRV8825 (elle pilote directement 4 fils via H-bridge).
 *
 * Hypothèses :
 *   - NEMA17 200 pas/tour (1.8°/pas).
 *   - MS1=MS2=MS3=HIGH sur le DRV8825 → 1/32 microstepping → 6400 µpas/tour.
 *   - 45° → 800 micro-pas.
 *
 * Câblage ESP32 ↔ DRV8825 :
 *   GPIO25 ──── STEP
 *   GPIO26 ──── DIR
 *   GPIO27 ──── EN     (LOW = driver actif)
 *   RESET et SLEEP déjà câblés HIGH sur la board.
 *   GND    ──── GND logique
 *   VMOT (12–24 V) + condo 100 µF
 *   A1/A2/B1/B2 ──── bobines NEMA17
 */

#include <AccelStepper.h>

const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;

const uint16_t FULL_STEPS_PER_REV = 200;
const uint8_t  MICROSTEP          = 32;     // MS1=MS2=MS3=HIGH
const long     STEPS_PER_REV      = (long)FULL_STEPS_PER_REV * MICROSTEP; // 6400

// Vitesse de croisière (µpas/s) et accélération (µpas/s²).
// 1600 µpas/s → 1 tour en 4 s → 45° en 0.5 s en vitesse constante,
// un peu plus en pratique à cause de la rampe.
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
  Serial.println("=== test-moteur2 : DRV8825 + AccelStepper ===");
  Serial.printf("Pas par tour : %ld — pas pour 45° : %ld\n",
                STEPS_PER_REV, stepsForAngle(45.0f));

  pinMode(EN_PIN, OUTPUT);
  delay(2);                     // charge pump
  digitalWrite(EN_PIN, LOW);    // active le driver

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

  Serial.println("[moteur] +0.1° (CW)");
  runToTargetBlocking(stepper.currentPosition() + steps);
  delay(PAUSE_MS);
  relayOn();
  Serial.println("Photo");
  delay(PAUSE_PHOTO_MS);
  
  relayOff();
    

}
