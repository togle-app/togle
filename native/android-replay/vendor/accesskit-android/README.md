# AccessKit Android adapter

This is the Android adapter for [AccessKit](https://accesskit.dev/).

This adapter is implemented in two layers:

* The `Adapter` struct is the core low-level adapter. It provides maximum flexibility in the application threading model, the interface between Java and native code, and the implementation of action callbacks, at the expense of requiring its caller to provide glue code.
* The `InjectingAdapter` struct injects accessibility into an arbitrary Android view without requiring the view class to be modified, at the expense of depending on a specific Java class and providing less flexibility in the aspects listed above.


This copy is AccessKit Android 0.4.2 from commit `5801c4a49ff9b2c9ec3f77b3c31272d0da4c5cd3`. Togle packages the Java delegate in its APK and loads it with the activity's class loader. The adapter uses the public accessibility delegate getter on Android 10 and later and marks nodes with an activation action as clickable.

Accessibility event delivery checks that the view is attached and the service is enabled. A service disconnect during delivery leaves the Rust UI running.
