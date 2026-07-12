/*
 * test-relay.ino
 *
 * Simple test of a relay module driven by an ESP32 DevKit V1.
 * The relay is wired to GPIO13.
 *
 * Wiring:
 *   ESP32 GPIO13 ----- IN  (logic input of the module)
 *   ESP32 5V (VIN) --- VCC (relay coil supply)
 *   ESP32 GND   ------ GND
 *
 * Most cheap relay modules are ACTIVE LOW:
 *   IN = LOW  -> coil energized -> NO contact closed
 *   IN = HIGH -> coil at rest   -> NO contact open
 *
 * If your module is active HIGH, set RELAY_ACTIVE_LOW to false below.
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
  Serial.println("=== test-relay: ESP32 GPIO13 ===");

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
