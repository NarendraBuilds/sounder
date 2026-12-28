# Keep kotlinx.serialization generated serializers for the protocol model.
-keepattributes *Annotation*, InnerClasses
-keepclassmembers @kotlinx.serialization.Serializable class app.sounder.deck.** {
    *** Companion;
    kotlinx.serialization.KSerializer serializer(...);
}
