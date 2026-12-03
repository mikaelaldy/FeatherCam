plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val releaseKeystorePath = providers.environmentVariable("FEATHERCAM_KEYSTORE_PATH").orNull
val releaseKeystorePassword = providers.environmentVariable("FEATHERCAM_KEYSTORE_PASSWORD").orNull
val releaseKeyAlias = providers.environmentVariable("FEATHERCAM_KEY_ALIAS").orNull
val releaseKeyPassword = providers.environmentVariable("FEATHERCAM_KEY_PASSWORD").orNull
val hasReleaseSigning = listOf(
    releaseKeystorePath, releaseKeystorePassword, releaseKeyAlias, releaseKeyPassword,
).all { !it.isNullOrBlank() }

android {
    namespace = "com.feathercam"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.feathercam"
        minSdk = 26
        targetSdk = 34
        versionCode = 5
        versionName = "0.3.2"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }

    val releaseSigning = if (hasReleaseSigning) {
        signingConfigs.create("release") {
            storeFile = file(requireNotNull(releaseKeystorePath))
            storePassword = releaseKeystorePassword
            keyAlias = releaseKeyAlias
            keyPassword = releaseKeyPassword
        }
    } else {
        signingConfigs.getByName("debug")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = releaseSigning
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    // The Android SDK's host-side android.jar contains only JSON stubs.
    testImplementation("org.json:json:20240303")
}
