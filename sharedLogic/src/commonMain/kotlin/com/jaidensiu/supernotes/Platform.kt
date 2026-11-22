package com.jaidensiu.supernotes

interface Platform {
    val name: String
}

expect fun getPlatform(): Platform
