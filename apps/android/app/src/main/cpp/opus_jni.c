#include <jni.h>
#include <opus.h>
#include <stdint.h>

static OpusEncoder *encoder_from(jlong handle) {
    return (OpusEncoder *) (intptr_t) handle;
}

JNIEXPORT jlong JNICALL
Java_com_avymic_app_OpusEncoder_nativeCreate(JNIEnv *env, jclass type, jint rate, jint bitrate) {
    (void) env;
    (void) type;
    int error = OPUS_OK;
    OpusEncoder *encoder = opus_encoder_create(rate, 1, OPUS_APPLICATION_VOIP, &error);
    if (error != OPUS_OK) {
        return 0;
    }
    if (opus_encoder_ctl(encoder, OPUS_SET_BITRATE(bitrate)) != OPUS_OK ||
        opus_encoder_ctl(encoder, OPUS_SET_SIGNAL(OPUS_SIGNAL_VOICE)) != OPUS_OK ||
        opus_encoder_ctl(encoder, OPUS_SET_INBAND_FEC(1)) != OPUS_OK) {
        opus_encoder_destroy(encoder);
        return 0;
    }
    return (jlong) (intptr_t) encoder;
}

JNIEXPORT jint JNICALL
Java_com_avymic_app_OpusEncoder_nativeSetExpectedLoss(JNIEnv *env, jclass type, jlong handle,
                                                      jint percent) {
    (void) env;
    (void) type;
    return opus_encoder_ctl(encoder_from(handle), OPUS_SET_PACKET_LOSS_PERC(percent));
}

JNIEXPORT jint JNICALL
Java_com_avymic_app_OpusEncoder_nativeEncode(JNIEnv *env, jclass type, jlong handle,
                                             jshortArray samples, jint frames, jbyteArray output) {
    (void) type;
    if ((*env)->GetArrayLength(env, samples) < frames) {
        return OPUS_BAD_ARG;
    }
    jshort *input = (*env)->GetShortArrayElements(env, samples, NULL);
    if (input == NULL) {
        return OPUS_ALLOC_FAIL;
    }
    jbyte *packet = (*env)->GetByteArrayElements(env, output, NULL);
    if (packet == NULL) {
        (*env)->ReleaseShortArrayElements(env, samples, input, JNI_ABORT);
        return OPUS_ALLOC_FAIL;
    }
    jint length = opus_encode(encoder_from(handle), input, frames, (unsigned char *) packet,
                              (*env)->GetArrayLength(env, output));
    (*env)->ReleaseByteArrayElements(env, output, packet, 0);
    (*env)->ReleaseShortArrayElements(env, samples, input, JNI_ABORT);
    return length;
}

JNIEXPORT void JNICALL
Java_com_avymic_app_OpusEncoder_nativeDestroy(JNIEnv *env, jclass type, jlong handle) {
    (void) env;
    (void) type;
    opus_encoder_destroy(encoder_from(handle));
}
