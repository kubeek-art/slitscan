
/*
 * test-moteur.ino
 *
 * Rotation de 45° d'un NEMA17 piloté par un DRV8825 sur ESP32 DevKit V1.
 *
 * Hypothèses :
 *   - NEMA17 standard : 200 pas/tour (1.8°/pas)
 *   - MS1, MS2, MS3 du DRV8825 sont tous à HIGH (jumpers sur le PCB)
 *     → microstepping 1/32 → 6400 micro-pas par tour
 *   - 45° = 6400 × 45/360 = 800 micro-pas
 *
 * Câblage ESP32 ↔ DRV8825 :
 *   GPIO25 ──── STEP
 *   GPIO26 ──── DIR
 *   GPIO27 ──── EN     (LOW = driver actif)
 *   GND    ──── GND logique
 *
 *   RESET et SLEEP sont déjà câblés au niveau HIGH sur la board
 *   (jumper RST↔SLP vers VCC ou pull-up matériel).
 *
 *   VMOT (12–24 V) ─── alim moteur + condo 100 µF aux bornes
 *   A1/A2/B1/B2  ──── bobines NEMA17
 *
 * Le sketch fait un aller (45° CW) puis un retour (45° CCW) en boucle.
 */

const uint8_t STEP_PIN  = 25;
const uint8_t DIR_PIN   = 26;
const uint8_t EN_PIN    = 27;

// Doit refléter l'état physique des pins MS1/MS2/MS3 du DRV8825.
// MS1=MS2=MS3=HIGH → 1/32 → MICROSTEP = 32.
// MS1=MS2=MS3=LOW  → pas entier → MICROSTEP = 1.
const uint16_t FULL_STEPS_PER_REV = 200;     // NEMA17 1.8°
const uint8_t  MICROSTEP          = 32;
const uint32_t STEPS_PER_REV      = FULL_STEPS_PER_REV * MICROSTEP;  // 6400

// Demi-période d'une impulsion STEP en µs (HIGH puis LOW de cette durée).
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
  Serial.println("=== test-moteur : DRV8825 1/32 sur ESP32 ===");
  Serial.printf("Pas par tour : %lu — pas pour 45° : %lu\n",
                (unsigned long)STEPS_PER_REV,
                (unsigned long)stepsForAngle(45.0f));

  pinMode(STEP_PIN, OUTPUT);
  pinMode(DIR_PIN,  OUTPUT);
  pinMode(EN_PIN,   OUTPUT);

  digitalWrite(STEP_PIN, LOW);
  delay(2);                       // laisser la charge pump remonter (~1 ms)
  digitalWrite(EN_PIN,   LOW);    // active le driver
}

void loop() {

  while (STEP_COUNTER < STEPS_PER_REV) {
    Serial.println("[moteur] 1 step");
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
