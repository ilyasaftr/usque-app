package net.klawu.transque

import android.app.Application

class TransqueApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        UiProcessReclaimer.install(this)
    }
}
