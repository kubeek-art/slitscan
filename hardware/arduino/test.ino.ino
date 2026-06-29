#define LED_PIN 2  // GPIO de la LED intégrée (souvent 2, parfois 5)

void setup() {
  Serial.begin(115200);
  delay(1000);  // laisse le temps au moniteur série de s'ouvrir
  Serial.println("Hello World depuis l'ESP32 !");
  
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