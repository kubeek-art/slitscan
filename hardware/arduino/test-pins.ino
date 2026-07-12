/*
 * test-pins.ino
 *
 * Wiring test: drives EN, DIR and STEP HIGH at the same time
 * for 3 s, then LOW for 3 s, in a loop.
 * The built-in blue LED (GPIO2 on ESP32 DevKit V1) follows the
 * pin state: ON = HIGH, OFF = LOW.
 *
 * Wiring to check with a multimeter (DC voltage mode, ground on ESP32 GND):
 *   GPIO25 (STEP)   -- should toggle 0 V / 3.3 V
 *   GPIO26 (DIR)    -- should toggle 0 V / 3.3 V
 *   GPIO27 (EN)     -- should toggle 0 V / 3.3 V
 *   GPIO2  (LED)    -- toggles with the others
 *
 * Note: during the HIGH phases, ENABLE = HIGH disables the DRV8825,
 * so the motor has no torque and does not turn. This is intentional,
 * to test only the logic signals with no risk.
 */

const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;
const uint8_t LED_PIN  = 2;     // built-in blue LED, ESP32 DevKit V1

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
  Serial.println("=== test-pins: EN/DIR/STEP + LED ===");

  pinMode(STEP_PIN, OUTPUT);
  pinMode(DIR_PIN,  OUTPUT);
  pinMode(EN_PIN,   OUTPUT);
  pinMode(LED_PIN,  OUTPUT);

  setAll(LOW);
}

void loop() {
  Serial.println("[pins] HIGH (3.3 V) - LED ON");
  setAll(HIGH);
  delay(HIGH_DURATION_MS);

  Serial.println("[pins] LOW  (0 V)   - LED OFF");
  setAll(LOW);
  delay(LOW_DURATION_MS);
}
