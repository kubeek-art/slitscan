/*
 * test-pins.ino
 *
 * Test de câblage : met EN, DIR et STEP simultanément à HIGH
 * pendant 3 s, puis à LOW pendant 3 s, en boucle.
 * La LED bleue intégrée (GPIO2 sur ESP32 DevKit V1) suit l'état
 * des broches : ALLUMÉE = HIGH, ÉTEINTE = LOW.
 *
 * Câblage à vérifier au multimètre (mode DC voltage, masse sur GND ESP32) :
 *   GPIO25 (STEP)   ── doit alterner 0 V / 3.3 V
 *   GPIO26 (DIR)    ── doit alterner 0 V / 3.3 V
 *   GPIO27 (EN)     ── doit alterner 0 V / 3.3 V
 *   GPIO2  (LED)    ── alterne avec les autres
 *
 * Note : pendant les phases HIGH, ENABLE = HIGH désactive le DRV8825,
 * donc le moteur n'a pas de couple et ne tourne pas. C'est volontaire
 * pour ne tester que les signaux logiques sans risque.
 */

const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;
const uint8_t LED_PIN  = 2;     // LED bleue intégrée ESP32 DevKit V1

const uint32_t HIGH_DURATION_MS = 3000;
const uint32_t LOW_DURATION_MS  = 3000;

void setAll(uint8_t level) {
  digitalWrite(STEP_PIN, level);
  digitalWrite(DIR_PIN,  level);
  digitalWrite(EN_PIN,   LOW);
  digitalWrite(LED_PIN,  level);
}

void setup() {
  Serial.begin(115200);
  delay(200);
  Serial.println();
  Serial.println("=== test-pins : EN/DIR/STEP + LED ===");

  pinMode(STEP_PIN, OUTPUT);
  pinMode(DIR_PIN,  OUTPUT);
  pinMode(EN_PIN,   OUTPUT);
  pinMode(LED_PIN,  OUTPUT);

  setAll(LOW);
}

void loop() {
  Serial.println("[pins] HIGH (3.3 V) — LED ON");
  setAll(HIGH);
  delay(HIGH_DURATION_MS);

  Serial.println("[pins] LOW  (0 V)   — LED OFF");
  setAll(LOW);
  delay(LOW_DURATION_MS);
}
