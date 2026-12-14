# Waku สำหรับ Android

Kotlin + Jetpack Compose, เล่นด้วย ExoPlayer (Media3), ดึงเว็บด้วย `crates/waku-core` ตัวเดียวกับบน Windows (ผ่าน JNI ใน `rust/`)

## บิลด์

ต้องมี Android SDK + NDK 27.3, Rust target `aarch64-linux-android` / `x86_64-linux-android` และ repo [rmp](https://github.com/sapph1rer/rmp) อยู่ข้าง repo นี้ (ใช้ HLS proxy ของ rmp)

```powershell
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
.\gradlew.bat assembleRelease
```

APK: `app/build/outputs/apk/release/app-release.apk` — เซ็นด้วย key ใน `~/.waku/` (`waku-release.jks` + `signing.properties` อยู่นอก repo เก็บสำรองไว้ ถ้าหายจะออกอัปเดตทับตัวเดิมไม่ได้); เครื่องที่ไม่มี key จะได้ APK แบบ debug key สำหรับใช้เองเท่านั้น

## ยังไม่มี

ดาวน์โหลด, Watch Party, Discord, ค้นหาด้วยภาพ
