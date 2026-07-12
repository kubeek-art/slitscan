#define LED_PIN 2  // GPIO of the built-in LED (often 2, sometimes 5)

void setup() {
  Serial.begin(115200);
  delay(1000);  // give the serial monitor time to open
  Serial.println("Hello World from the ESP32!");

  pinMode(LED_PIN, OUTPUT);
}

void loop() {
  digitalWrite(LED_PIN, HIGH);
  Serial.println("LED ON");
  delay(1000);

  digitalWrite(LED_PIN, LOW);
  Serial.println("LED OFF");
  delay(1000);
}
