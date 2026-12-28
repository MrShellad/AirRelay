package com.airrelay.android

import android.app.Application
import com.airrelay.android.app.AirRelayCoordinator

class AirRelayApplication : Application() {
    lateinit var coordinator: AirRelayCoordinator
        private set

    override fun onCreate() {
        super.onCreate()
        coordinator = AirRelayCoordinator(this)
    }

    override fun onTerminate() {
        coordinator.shutdown()
        super.onTerminate()
    }
}
