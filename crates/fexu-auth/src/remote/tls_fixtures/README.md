# TLS test fixtures

Synthetic P-256 CA and leaf certificate with DNS SAN `identity.example.test`, valid 2020–2120, and a public test-only leaf PKCS#8 private key. Hex-encoded DER; compiled only by unit tests. The CA private key is not stored. Never use these fixtures in deployment. No production trust configuration accepts this CA.
