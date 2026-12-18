plugins {
    id("com.android.application")
}

android {
    namespace = "com.lhmc.mediacentre"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.lhmc.mediacentre"
        minSdk = 24
        targetSdk = 35
        versionCode = 5
        versionName = "0.0.5"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Signed with standard local debug key so APK installs directly via sideload/adb on Android phones, tablets & TVs
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
