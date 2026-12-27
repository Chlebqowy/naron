package io.github.chlebqowy.naron

import android.content.Intent
import android.content.pm.ApplicationInfo
import androidx.car.app.CarAppService
import androidx.car.app.Screen
import androidx.car.app.Session
import androidx.car.app.validation.HostValidator
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner

/** Naron on the car's screen (Android Auto), drawn by the car from the templates of [CarScreens]. */
class NaronCarAppService : CarAppService() {
    /** Only Google's car hosts may show it; a debug build also lets test hosts in. */
    override fun createHostValidator(): HostValidator =
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
            HostValidator.ALLOW_ALL_HOSTS_VALIDATOR
        } else {
            HostValidator.Builder(applicationContext).addAllowedHosts(androidx.car.app.R.array.hosts_allowlist_sample).build()
        }

    override fun onCreateSession(): Session = object : Session() {
        override fun onCarConfigurationChanged(newConfiguration: android.content.res.Configuration) {
            HandsFree.car?.update()
        }

        override fun onCreateScreen(intent: Intent): Screen {
            val screens = CarScreens(carContext)
            lifecycle.addObserver(object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) = screens.close()
            })
            return screens.home
        }
    }
}
