/*
 * test-relay.ino
 *
 * Test simple d'un module relais piloté par un ESP32 DevKit V1.
 * Le relais est branché sur GPIO13.
 *
 * Câblage :
 *   ESP32 GPIO13 ───── IN  (entrée logique du module)
 *   ESP32 5V (VIN) ─── VCC (alim bobine du relais)
 *   ESP32 GND   ────── GND
 *
 * La plupart des modules relais chinois sont ACTIFS À L'ÉTAT BAS :
 *   IN = LOW  → bobine alimentée → contact NO fermé
 *   IN = HIGH → bobine au repos  → contact NO ouvert
 *
 * Si ton module est actif HIGH, mets RELAY_ACTIVE_LOW à false ci-dessous.
 */

const uint8_t RELAY_PIN = 13;
const bool RELAY_ACTIVE_LOW = true;

const uint32_t ON_DURATION_MS  = 2000;
const uint32_t OFF_DURATION_MS = 2000;

inline void relayOn()  { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? LOW  : HIGH); }
inline void relayOff() { digitalWrite(RELAY_PIN, RELAY_ACTIVE_LOW ? HIGH : LOW);  }

void setup() {
  Serial.begin(115200);
  delay(200);
  Serial.println();
  Serial.println("=== test-relay : ESP32 GPIO13 ===");

  pinMode(RELAY_PIN, OUTPUT);
  relayOff();
}

void loop() {
  Serial.println("[relay] ON");
  relayOn();
  delay(ON_DURATION_MS);

  Serial.println("[relay] OFF");
  relayOff();
  delay(OFF_DURATION_MS);
}
